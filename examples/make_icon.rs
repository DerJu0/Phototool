//! Erzeugt das App-Icon (`assets/icon.ico`, `assets/icon.png`, `assets/icon-1024.png`).
//!
//! ```text
//! cargo run --release --example make_icon
//! ```
//!
//! Das Icon wird mit Signed-Distance-Funktionen gezeichnet (kantenglatt) und
//! anschließend für jede ICO-Größe mit Lanczos herunterskaliert.
//! Motiv: gestapelte Fotos mit Bergen und Sonne plus Etikett (Kategorie/Tag)
//! auf einem Violett-Cyan-Verlauf.

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::FilterType;
use image::{ExtendedColorType, Rgba, RgbaImage};
use std::path::Path;

const S: u32 = 1024;

#[derive(Clone, Copy)]
struct V(f32, f32);
impl std::ops::Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1)
    }
}
impl std::ops::Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V(self.0 * k, self.1 * k)
    }
}
impl V {
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1
    }
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    /// Punkt in ein um `c` gedrehtes lokales Koordinatensystem überführen.
    fn local(self, c: V, deg: f32) -> V {
        let (s, co) = (-deg.to_radians()).sin_cos();
        let d = self - c;
        V(d.0 * co - d.1 * s, d.0 * s + d.1 * co)
    }
}

fn sd_round_box(p: V, half: V, r: f32) -> f32 {
    let q = V(p.0.abs() - half.0 + r, p.1.abs() - half.1 + r);
    V(q.0.max(0.0), q.1.max(0.0)).len() + q.0.max(q.1).min(0.0) - r
}

fn sd_circle(p: V, r: f32) -> f32 {
    p.len() - r
}

fn sd_polygon(p: V, v: &[V]) -> f32 {
    let mut d = (p - v[0]).dot(p - v[0]);
    let mut s = 1.0;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let e = v[j] - v[i];
        let w = p - v[i];
        let b = w - e * (w.dot(e) / e.dot(e)).clamp(0.0, 1.0);
        d = d.min(b.dot(b));
        let c1 = p.1 >= v[i].1;
        let c2 = p.1 < v[j].1;
        let c3 = e.0 * w.1 > e.1 * w.0;
        if (c1 && c2 && c3) || (!c1 && !c2 && !c3) {
            s = -s;
        }
        j = i;
    }
    s * d.sqrt()
}

/// Abdeckung (0..1) aus einer Distanz in normierten Koordinaten – kantenglatt.
fn cov(d: f32) -> f32 {
    (0.5 - d * S as f32).clamp(0.0, 1.0)
}

fn soft(d: f32, width: f32) -> f32 {
    (1.0 - d / width).clamp(0.0, 1.0).powi(2)
}

fn hex(c: u32) -> [f32; 3] {
    [
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    ]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Premultiplied "over"-Komposition.
fn over(dst: &mut [f32; 4], c: [f32; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    for i in 0..3 {
        dst[i] = c[i] * a + dst[i] * (1.0 - a);
    }
    dst[3] = a + dst[3] * (1.0 - a);
}

fn shade(p: V) -> [f32; 4] {
    let mut px = [0.0f32; 4];

    // ---- Hintergrund: abgerundetes Quadrat mit Verlauf
    let bg = sd_round_box(p - V(0.5, 0.5), V(0.46, 0.46), 0.09);
    let t = (p.0 * 0.55 + p.1 * 0.45 - 0.05) / 0.9;
    let mut c = mix(hex(0x232428), hex(0x111113), t);
    c = mix(c, [1.0; 3], 0.10 * (1.0 - p.1).powi(3)); // Lichtkante oben
    over(&mut px, c, cov(bg));
    let inside = cov(bg);

    // ---- Hinteres Foto (gedreht, halbtransparent)
    let back = sd_round_box(p.local(V(0.50, 0.44), 11.0), V(0.255, 0.20), 0.012);
    over(&mut px, [0.0; 3], 0.18 * soft(back - 0.0, 0.05) * inside);
    over(&mut px, [1.0; 3], 0.42 * cov(back) * inside);

    // ---- Vorderes Foto
    let fc = V(0.45, 0.47);
    let fr = -7.0;
    let lp = p.local(fc, fr);
    let front = sd_round_box(lp, V(0.275, 0.215), 0.012);
    over(
        &mut px,
        [0.05, 0.02, 0.2],
        0.30 * soft(
            sd_round_box(lp - V(0.0, 0.02), V(0.275, 0.215), 0.012),
            0.06,
        ) * inside,
    );
    over(&mut px, [1.0; 3], cov(front));

    // Bildfläche im Foto
    let inner = sd_round_box(lp, V(0.235, 0.175), 0.006);
    let inner_cov = cov(inner);
    let sky = mix(hex(0xE9E9E4), hex(0xF7F7F3), (lp.1 + 0.175) / 0.35);
    over(&mut px, sky, inner_cov);
    // Sonne
    over(
        &mut px,
        hex(0xFFE400),
        cov(sd_circle(lp - V(0.11, -0.085), 0.045)) * inner_cov,
    );
    // Berge
    let m1 = sd_polygon(lp, &[V(-0.26, 0.19), V(-0.07, -0.06), V(0.12, 0.19)]);
    over(
        &mut px,
        mix(hex(0x2A2B30), hex(0x141416), (lp.1 + 0.06) / 0.25),
        cov(m1) * inner_cov,
    );
    let m2 = sd_polygon(lp, &[V(-0.02, 0.19), V(0.12, 0.0), V(0.27, 0.19)]);
    over(
        &mut px,
        mix(hex(0x7A7B80), hex(0x55565B), (lp.1) / 0.19),
        cov(m2) * inner_cov,
    );

    // ---- Etikett (Tag) unten rechts
    let tc = V(0.695, 0.705);
    let tp = p.local(tc, -38.0);
    let tag_shape = [
        V(-0.12, -0.075),
        V(0.06, -0.075),
        V(0.135, 0.0),
        V(0.06, 0.075),
        V(-0.12, 0.075),
    ];
    let tag = sd_polygon(tp, &tag_shape) - 0.018;
    over(
        &mut px,
        [0.08, 0.02, 0.25],
        0.35 * soft(tag - 0.005, 0.05) * inside,
    );
    over(&mut px, [1.0; 3], cov(tag - 0.022)); // weißer Rand
    let hole = sd_circle(tp - V(0.075, 0.0), 0.022);
    let tag_col = mix(hex(0xFFEA00), hex(0xFFD000), (tp.0 + 0.12) / 0.26);
    over(&mut px, tag_col, cov(tag) * (1.0 - cov(hole)));
    // Loch: Rand weiß, Innenfläche zeigt die weiße Umrandung
    over(&mut px, [1.0; 3], cov(hole));
    // Glanzlinie auf dem Etikett
    let shine = sd_round_box(tp - V(-0.03, -0.035), V(0.07, 0.007), 0.007);
    over(&mut px, [1.0; 3], 0.35 * cov(shine) * cov(tag));

    px
}

fn render() -> RgbaImage {
    RgbaImage::from_fn(S, S, |x, y| {
        let p = V((x as f32 + 0.5) / S as f32, (y as f32 + 0.5) / S as f32);
        let c = shade(p);
        let a = c[3];
        let un = |v: f32| {
            if a > 0.0 {
                (v / a).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Rgba([
            (un(c[0]) * 255.0).round() as u8,
            (un(c[1]) * 255.0).round() as u8,
            (un(c[2]) * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        ])
    })
}

fn main() {
    let out = Path::new("assets");
    std::fs::create_dir_all(out).unwrap();
    let big = render();
    big.save(out.join("icon-1024.png")).unwrap();
    image::imageops::resize(&big, 256, 256, FilterType::Lanczos3)
        .save(out.join("icon.png"))
        .unwrap();

    let frames: Vec<IcoFrame> = [256u32, 128, 64, 48, 32, 24, 16]
        .iter()
        .map(|&s| {
            let img = image::imageops::resize(&big, s, s, FilterType::Lanczos3);
            IcoFrame::as_png(img.as_raw(), s, s, ExtendedColorType::Rgba8).unwrap()
        })
        .collect();
    let f = std::fs::File::create(out.join("icon.ico")).unwrap();
    IcoEncoder::new(f).encode_images(&frames).unwrap();
    println!("Icon geschrieben nach {}", out.display());
}
