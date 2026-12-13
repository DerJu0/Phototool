//! Optionale Synchronisierung über einen MariaDB-/MySQL-Server.
//!
//! Übertragen werden nur Zuordnungen, keine Fotos: Kategorien (mit Taste),
//! Unterkategorien (mit Hauptkategorie), gespeicherte Orte sowie je Foto
//! Kategorien, Unterkategorien, Sterne, Farbmarke und von Hand gesetzter Ort.
//!
//! **Fotos erkennen:** Dateiname + Größe + Aufnahmedatum. Laufwerksbuchstaben und
//! Ordner dürfen sich zwischen den PCs also unterscheiden.
//!
//! **Ablauf:** Der Server hat eine Tabelle `pt_items` (ein Eintrag je Kategorie,
//! Unterkategorie, Ort bzw. Foto) und einen Zähler, der bei jedem Hochladen um
//! eins steigt. Jeder PC merkt sich, bis zu welcher Version er abgeholt hat, und
//! je Eintrag den Hash beim letzten Abgleich (`sync_state`):
//!
//! 1. Neue Server-Einträge abholen. Ist der Eintrag lokal seit dem letzten Abgleich
//!    unverändert, gilt der Server-Stand. Beim allerersten Abgleich eines Eintrags
//!    wird zusammengeführt (Kategorien vereinigt, höhere Sternzahl …). Wurde er
//!    lokal *und* auf dem Server geändert, gewinnt der lokale Stand.
//! 2. Lokal geänderte Einträge hochladen (in einer Transaktion, die den Zähler
//!    sperrt – so entstehen Versionen in Commit-Reihenfolge).
//!
//! Löschen von Kategorien, Unterkategorien und Orten wird nicht übertragen
//! (nur dass sie keinem Foto mehr zugeordnet sind).

use crate::db::{Db, SyncPhoto};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;
use xxhash_rust::xxh3::{xxh3_128, xxh3_64};

/// Einstellung mit der Verbindung (ohne Passwort)
pub const KEY_CONFIG: &str = "sync_config";
/// Server, zu dem `sync_state` gehört
const KEY_SERVER: &str = "sync_server";
/// Höchste abgeholte Version
const KEY_VERSION: &str = "sync_version";
/// Zeitpunkt des letzten erfolgreichen Abgleichs
pub const KEY_LAST: &str = "sync_last";

// ================================================================= Einstellungen

/// Verbindung zum Server. Das Passwort liegt im Schlüsselbund des Systems
/// (Windows: Anmeldeinformationsverwaltung), siehe [`save_password`].
#[derive(Debug, Clone, PartialEq)]
pub struct SyncConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    /// Automatisch alle n Minuten abgleichen (0 = nur beim Start und von Hand)
    pub interval_min: u32,
    pub tls: TlsMode,
    /// Eigene Zertifizierungsstelle (PEM), z. B. für einen selbst betriebenen Server;
    /// leer = übliche öffentliche Zertifizierungsstellen
    pub ca_file: String,
}

/// Verschlüsselung der Verbindung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsMode {
    /// Verschlüsselt, Zertifikat und Servername werden geprüft (Standard)
    #[default]
    Verify,
    /// Verschlüsselt, aber jedes Zertifikat wird akzeptiert
    NoVerify,
    /// Unverschlüsselt – nur im eigenen Netz sinnvoll
    Off,
}

impl TlsMode {
    pub const ALL: [TlsMode; 3] = [TlsMode::Verify, TlsMode::NoVerify, TlsMode::Off];

    pub fn label(self) -> &'static str {
        match self {
            TlsMode::Verify => "Verschlüsselt (Zertifikat prüfen) – empfohlen",
            TlsMode::NoVerify => "Verschlüsselt, Zertifikat nicht prüfen",
            TlsMode::Off => "Unverschlüsselt – nur im eigenen Netz",
        }
    }

    fn key(self) -> &'static str {
        match self {
            TlsMode::Verify => "verify",
            TlsMode::NoVerify => "noverify",
            TlsMode::Off => "off",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "noverify" => TlsMode::NoVerify,
            "off" => TlsMode::Off,
            _ => TlsMode::Verify,
        }
    }
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 3306,
            user: String::new(),
            database: "phototool".into(),
            interval_min: 5,
            tls: TlsMode::Verify,
            ca_file: String::new(),
        }
    }
}

impl SyncConfig {
    pub fn load(db: &Db) -> Self {
        db.setting(KEY_CONFIG)
            .map(|s| Self::parse(&s))
            .unwrap_or_default()
    }

    pub fn save(&self, db: &Db) -> Result<()> {
        db.set_setting(KEY_CONFIG, &self.to_setting())
    }

    fn parse(s: &str) -> Self {
        let mut c = Self::default();
        for line in s.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "enabled" => c.enabled = v == "1",
                "host" => c.host = v.into(),
                "port" => c.port = v.parse().unwrap_or(3306),
                "user" => c.user = v.into(),
                "database" => c.database = v.into(),
                "interval" => c.interval_min = v.parse().unwrap_or(5),
                "tls" => c.tls = TlsMode::from_key(v),
                "ca" => c.ca_file = v.into(),
                _ => {}
            }
        }
        c
    }

    fn to_setting(&self) -> String {
        format!(
            "enabled={}\nhost={}\nport={}\nuser={}\ndatabase={}\ninterval={}\ntls={}\nca={}",
            if self.enabled { 1 } else { 0 },
            self.host.trim(),
            self.port,
            self.user.trim(),
            self.database.trim(),
            self.interval_min,
            self.tls.key(),
            self.ca_file.trim()
        )
    }

    /// „benutzer@server:3306/datenbank“ – auch Schlüssel für das Passwort.
    pub fn ident(&self) -> String {
        format!(
            "{}@{}:{}/{}",
            self.user.trim(),
            self.host.trim(),
            self.port,
            self.database.trim()
        )
    }

    pub fn is_complete(&self) -> bool {
        !self.host.trim().is_empty()
            && !self.user.trim().is_empty()
            && valid_db_name(&self.database)
    }
}

fn valid_db_name(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

const KEYRING_SERVICE: &str = "Phototool-Sync";

/// Speichert das Passwort im Schlüsselbund des Systems.
pub fn save_password(cfg: &SyncConfig, password: &str) -> Result<()> {
    keyring::Entry::new(KEYRING_SERVICE, &cfg.ident())?
        .set_password(password)
        .context("Passwort konnte nicht in der Anmeldeinformationsverwaltung gespeichert werden")
}

/// Liest das Passwort aus dem Schlüsselbund (`None` = keins gespeichert).
pub fn load_password(cfg: &SyncConfig) -> Result<Option<String>> {
    match keyring::Entry::new(KEYRING_SERVICE, &cfg.ident())?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context("Passwort konnte nicht gelesen werden"),
    }
}

pub fn delete_password(cfg: &SyncConfig) {
    if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, &cfg.ident()) {
        let _ = e.delete_credential();
    }
}

/// Name dieses PCs (steht auf dem Server bei jedem Eintrag).
pub fn client_name() -> String {
    let n = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unbekannt".into());
    n.chars().take(64).collect()
}

// ================================================================= Einträge

/// Ein synchronisierter Eintrag.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Cat {
        name: String,
        hotkey: Option<u8>,
    },
    Tag {
        name: String,
        parent: Option<String>,
    },
    Place {
        name: String,
        lat: f64,
        lon: f64,
    },
    Photo {
        key: String,
        meta: SyncPhoto,
    },
}

/// Schlüssel eines Fotos über PCs hinweg.
pub fn photo_key(name: &str, size: u64, date: &str) -> String {
    format!("{}|{size}|{date}", name.to_lowercase())
}

fn lc(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Namen ohne Rücksicht auf Groß-/Kleinschreibung sortieren und entdoppeln.
fn norm_names(v: &mut Vec<String>) {
    v.retain(|s| !s.trim().is_empty());
    v.sort_by_key(|s| lc(s));
    v.dedup_by(|a, b| lc(a) == lc(b));
}

fn round(x: f64) -> i64 {
    (x * 1e6).round() as i64
}

impl Item {
    fn kind(&self) -> char {
        match self {
            Item::Cat { .. } => 'c',
            Item::Tag { .. } => 't',
            Item::Place { .. } => 'p',
            Item::Photo { .. } => 'f',
        }
    }

    fn ident(&self) -> String {
        match self {
            Item::Cat { name, .. } | Item::Tag { name, .. } | Item::Place { name, .. } => {
                format!("{}:{}", self.kind(), lc(name))
            }
            Item::Photo { key, .. } => format!("f:{key}"),
        }
    }

    /// Server-Schlüssel: 32 Hex-Zeichen
    fn id(&self) -> String {
        format!("{:032x}", xxh3_128(self.ident().as_bytes()))
    }

    /// Hash des Inhalts (Groß-/Kleinschreibung zählt nicht, Positionen auf 6 Stellen)
    fn hash(&self) -> i64 {
        let s = match self {
            Item::Cat { name, hotkey } => format!("c\x1f{}\x1f{hotkey:?}", lc(name)),
            Item::Tag { name, parent } => {
                format!("t\x1f{}\x1f{:?}", lc(name), parent.as_deref().map(lc))
            }
            Item::Place { name, lat, lon } => {
                format!("p\x1f{}\x1f{}\x1f{}", lc(name), round(*lat), round(*lon))
            }
            Item::Photo { key, meta } => {
                let names = |v: &[String]| v.iter().map(|s| lc(s)).collect::<Vec<_>>().join("\x1e");
                format!(
                    "f\x1f{key}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{:?}\x1f{:?}",
                    names(&meta.categories),
                    names(&meta.tags),
                    meta.rating,
                    meta.label,
                    meta.place.as_deref().map(lc),
                    meta.pos.map(|(a, b)| (round(a), round(b)))
                )
            }
        };
        xxh3_64(s.as_bytes()) as i64
    }

    fn to_json(&self) -> String {
        match self {
            Item::Cat { name, hotkey } => json!({ "n": name, "h": hotkey }),
            Item::Tag { name, parent } => json!({ "n": name, "p": parent }),
            Item::Place { name, lat, lon } => json!({ "n": name, "lat": lat, "lon": lon }),
            Item::Photo { key, meta } => json!({
                "k": key,
                "c": meta.categories,
                "t": meta.tags,
                "r": meta.rating,
                "l": meta.label,
                "p": meta.place,
                "g": meta.pos.map(|(a, b)| [a, b]),
            }),
        }
        .to_string()
    }

    fn from_json(kind: &str, data: &str) -> Result<Item> {
        let v: Json = serde_json::from_str(data)?;
        let s = |k: &str| v.get(k).and_then(Json::as_str).map(str::to_string);
        let f = |k: &str| v.get(k).and_then(Json::as_f64);
        let u8_ = |k: &str| v.get(k).and_then(Json::as_u64).map(|x| x.min(255) as u8);
        let list = |k: &str| -> Vec<String> {
            v.get(k)
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let name = || {
            s("n")
                .filter(|n| !n.trim().is_empty())
                .context("Name fehlt")
        };
        Ok(match kind {
            "c" => Item::Cat {
                name: name()?,
                hotkey: u8_("h").filter(|k| (1..=9).contains(k)),
            },
            "t" => Item::Tag {
                name: name()?,
                parent: s("p").filter(|p| !p.trim().is_empty()),
            },
            "p" => Item::Place {
                name: name()?,
                lat: f("lat").context("Breite fehlt")?,
                lon: f("lon").context("Länge fehlt")?,
            },
            "f" => {
                let mut meta = SyncPhoto {
                    categories: list("c"),
                    tags: list("t"),
                    rating: u8_("r").unwrap_or(0).min(5),
                    label: u8_("l").unwrap_or(0).min(5),
                    place: s("p").filter(|p| !p.trim().is_empty()),
                    pos: v
                        .get("g")
                        .and_then(Json::as_array)
                        .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))),
                };
                norm_names(&mut meta.categories);
                norm_names(&mut meta.tags);
                Item::Photo {
                    key: s("k").context("Schlüssel fehlt")?,
                    meta,
                }
            }
            k => bail!("Unbekannte Art „{k}“"),
        })
    }
}

/// Erster Abgleich eines Eintrags, der lokal und auf dem Server existiert:
/// nichts geht verloren.
fn merge(local: &Item, server: &Item) -> Item {
    match (local, server) {
        (Item::Cat { name, hotkey }, Item::Cat { hotkey: h2, .. }) => Item::Cat {
            name: name.clone(),
            hotkey: hotkey.or(*h2),
        },
        (Item::Tag { name, parent }, Item::Tag { parent: p2, .. }) => Item::Tag {
            name: name.clone(),
            parent: parent.clone().or_else(|| p2.clone()),
        },
        (Item::Photo { key, meta: a }, Item::Photo { meta: b, .. }) => {
            let mut m = SyncPhoto {
                categories: a.categories.iter().chain(&b.categories).cloned().collect(),
                tags: a.tags.iter().chain(&b.tags).cloned().collect(),
                rating: a.rating.max(b.rating),
                label: if a.label != 0 { a.label } else { b.label },
                place: a.place.clone().or_else(|| b.place.clone()),
                pos: a.pos.or(b.pos),
            };
            if a.place.is_some() || a.pos.is_some() {
                m.place = a.place.clone();
                m.pos = a.pos;
            }
            norm_names(&mut m.categories);
            norm_names(&mut m.tags);
            Item::Photo {
                key: key.clone(),
                meta: m,
            }
        }
        // Orte: lokale Position gewinnt
        _ => local.clone(),
    }
}

/// Lokaler Stand eines Eintrags (bei Fotos: alle Fotos mit diesem Schlüssel).
struct Local {
    item: Item,
    ids: Vec<i64>,
}

fn snapshot(db: &Db) -> Result<HashMap<String, Local>> {
    let mut out = HashMap::new();
    let mut add = |item: Item, ids: Vec<i64>| {
        out.insert(item.id(), Local { item, ids });
    };
    for c in db.categories()? {
        add(
            Item::Cat {
                name: c.name,
                hotkey: c.hotkey,
            },
            vec![],
        );
    }
    for (name, parent) in db.sync_tag_defs()? {
        add(Item::Tag { name, parent }, vec![]);
    }
    for p in db.places()? {
        add(
            Item::Place {
                name: p.name,
                lat: p.lat,
                lon: p.lon,
            },
            vec![],
        );
    }
    // Fotos mit gleichem Schlüssel (Kopien) zusammenfassen
    let mut photos: BTreeMap<String, (Vec<i64>, SyncPhoto)> = BTreeMap::new();
    for (id, name, size, date, mut meta) in db.sync_photos()? {
        norm_names(&mut meta.categories);
        norm_names(&mut meta.tags);
        let e = photos
            .entry(photo_key(&name, size, &date))
            .or_insert_with(|| (Vec::new(), meta.clone()));
        if e.1 != meta {
            if let Item::Photo { meta: m, .. } = merge(
                &Item::Photo {
                    key: String::new(),
                    meta: e.1.clone(),
                },
                &Item::Photo {
                    key: String::new(),
                    meta,
                },
            ) {
                e.1 = m;
            }
        }
        e.0.push(id);
    }
    for (key, (ids, meta)) in photos {
        add(Item::Photo { key, meta }, ids);
    }
    Ok(out)
}

/// Übernimmt einen Eintrag lokal und liefert den Hash des tatsächlichen Stands.
/// Der kann abweichen: Eine Taste 1–9, die hier schon vergeben ist, bleibt frei –
/// dieser Stand wird dann nicht als „lokal geändert“ zurückgeschickt.
fn apply(db: &Db, item: &Item, ids: &[i64]) -> Result<i64> {
    match item {
        Item::Cat { name, hotkey } => {
            let id = db.sync_apply_category(name, *hotkey)?;
            let actual = db
                .categories()?
                .into_iter()
                .find(|c| c.id == id)
                .and_then(|c| c.hotkey);
            return Ok(Item::Cat {
                name: name.clone(),
                hotkey: actual,
            }
            .hash());
        }
        Item::Tag { name, parent } => {
            db.sync_apply_tag(name, parent.as_deref())?;
        }
        Item::Place { name, lat, lon } => {
            db.sync_apply_place(name, *lat, *lon)?;
        }
        Item::Photo { meta, .. } => db.sync_apply_photo(ids, meta)?,
    }
    Ok(item.hash())
}

// ================================================================= Server

/// Ein Eintrag, wie er auf dem Server liegt.
#[derive(Debug, Clone)]
pub struct Remote {
    pub id: String,
    pub kind: String,
    pub data: String,
    pub version: i64,
}

/// Zugriff auf den Server (MariaDB oder – in Tests – im Speicher).
pub trait Server {
    /// Kennung, zu der der lokale Abgleich-Stand gehört
    fn identity(&self) -> String;
    /// Alle Einträge mit Version > `since`, aufsteigend
    fn pull(&mut self, since: i64) -> Result<Vec<Remote>>;
    /// Einträge hochladen; liefert die neue Version
    fn push(&mut self, items: &[Remote], client: &str) -> Result<i64>;
}

/// TLS-Einstellungen für den Verbindungsaufbau (`None` = unverschlüsselt).
fn ssl_opts(cfg: &SyncConfig) -> Result<Option<mysql::SslOpts>> {
    let ca = cfg.ca_file.trim();
    Ok(match cfg.tls {
        TlsMode::Off => None,
        TlsMode::NoVerify => Some(
            mysql::SslOpts::default()
                .with_danger_accept_invalid_certs(true)
                .with_danger_skip_domain_validation(true),
        ),
        TlsMode::Verify => {
            let mut o = mysql::SslOpts::default();
            if !ca.is_empty() {
                let p = std::path::PathBuf::from(ca);
                if !p.is_file() {
                    bail!("Zertifikatsdatei {} nicht gefunden", p.display());
                }
                o = o.with_root_cert_path(Some(p));
            }
            Some(o)
        }
    })
}

/// Verständlicher Zusatz zu typischen TLS-Fehlern.
fn tls_hint(cfg: &SyncConfig, err: &str) -> &'static str {
    let e = err.to_lowercase();
    if cfg.tls == TlsMode::Off {
        return "";
    }
    if e.contains("does not support ssl")
        || e.contains("ssl is not supported")
        || e.contains("server does not have this capability")
    {
        " – der Server bietet keine Verschlüsselung an"
    } else if e.contains("certificate")
        || e.contains("unknownissuer")
        || e.contains("notvalidforname")
    {
        " – das Zertifikat des Servers ist nicht vertrauenswürdig oder gehört zu einem anderen \
         Namen. Tipp: als Server den Namen aus dem Zertifikat verwenden (oft der Hostname des \
         Hosters), eine eigene Zertifikatsdatei angeben oder notfalls „Zertifikat nicht prüfen“ wählen"
    } else {
        ""
    }
}

/// MariaDB-/MySQL-Server.
pub struct MySqlServer {
    conn: mysql::Conn,
    ident: String,
}

impl MySqlServer {
    pub fn connect(cfg: &SyncConfig, password: &str) -> Result<Self> {
        use mysql::prelude::Queryable;
        if !cfg.is_complete() {
            bail!("Server, Benutzer und Datenbank (nur Buchstaben, Ziffern, _ und -) angeben");
        }
        let opts = mysql::OptsBuilder::new()
            .ip_or_hostname(Some(cfg.host.trim().to_string()))
            .tcp_port(cfg.port)
            .user(Some(cfg.user.trim().to_string()))
            .pass(Some(password.to_string()))
            .db_name(Some(cfg.database.trim().to_string()))
            .tcp_connect_timeout(Some(Duration::from_secs(8)))
            .read_timeout(Some(Duration::from_secs(120)))
            .write_timeout(Some(Duration::from_secs(120)))
            .ssl_opts(ssl_opts(cfg)?);
        let mut conn = mysql::Conn::new(opts).map_err(|e| {
            let hint = tls_hint(cfg, &e.to_string());
            anyhow::Error::new(e).context(format!(
                "Keine Verbindung zu {}:{} (Datenbank „{}“){hint}",
                cfg.host.trim(),
                cfg.port,
                cfg.database.trim()
            ))
        })?;
        for sql in [
            "CREATE TABLE IF NOT EXISTS pt_counter (
                id TINYINT NOT NULL PRIMARY KEY,
                v  BIGINT  NOT NULL
             ) ENGINE=InnoDB",
            "INSERT IGNORE INTO pt_counter (id, v) VALUES (1, 0)",
            "CREATE TABLE IF NOT EXISTS pt_items (
                id      CHAR(32)    NOT NULL PRIMARY KEY,
                kind    CHAR(1)     NOT NULL,
                data    MEDIUMTEXT  NOT NULL,
                version BIGINT      NOT NULL,
                client  VARCHAR(64) NOT NULL DEFAULT '',
                changed TIMESTAMP   NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
                KEY idx_version (version)
             ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin",
        ] {
            conn.query_drop(sql).context(
                "Tabellen auf dem Server konnten nicht angelegt werden – der Benutzer braucht \
                 auf die Datenbank die Rechte SELECT, INSERT, UPDATE und CREATE",
            )?;
        }
        Ok(Self {
            conn,
            ident: format!("mysql://{}", cfg.ident()),
        })
    }

    /// Anzahl Einträge auf dem Server (für „Verbindung testen“).
    pub fn count(&mut self) -> Result<u64> {
        use mysql::prelude::Queryable;
        Ok(self
            .conn
            .query_first::<u64, _>("SELECT COUNT(*) FROM pt_items")?
            .unwrap_or(0))
    }
}

impl Server for MySqlServer {
    fn identity(&self) -> String {
        self.ident.clone()
    }

    fn pull(&mut self, since: i64) -> Result<Vec<Remote>> {
        use mysql::prelude::Queryable;
        Ok(self.conn.exec_map(
            "SELECT id, kind, data, version FROM pt_items WHERE version > ? ORDER BY version",
            (since,),
            |(id, kind, data, version): (String, String, String, i64)| Remote {
                id,
                kind,
                data,
                version,
            },
        )?)
    }

    fn push(&mut self, items: &[Remote], client: &str) -> Result<i64> {
        use mysql::prelude::Queryable;
        let mut tx = self.conn.start_transaction(mysql::TxOpts::default())?;
        // Sperrt den Zähler bis zum Commit → Versionen in Commit-Reihenfolge
        tx.query_drop("UPDATE pt_counter SET v = v + 1 WHERE id = 1")?;
        let v: i64 = tx
            .query_first("SELECT v FROM pt_counter WHERE id = 1")?
            .context("Zähler auf dem Server fehlt")?;
        for chunk in items.chunks(200) {
            let ph = vec!["(?, ?, ?, ?, ?)"; chunk.len()].join(", ");
            let sql = format!(
                "INSERT INTO pt_items (id, kind, data, version, client) VALUES {ph}
                 ON DUPLICATE KEY UPDATE kind = VALUES(kind), data = VALUES(data),
                    version = VALUES(version), client = VALUES(client)"
            );
            let mut params: Vec<mysql::Value> = Vec::with_capacity(chunk.len() * 5);
            for it in chunk {
                params.push(it.id.clone().into());
                params.push(it.kind.clone().into());
                params.push(it.data.clone().into());
                params.push(v.into());
                params.push(client.into());
            }
            tx.exec_drop(sql, mysql::Params::Positional(params))?;
        }
        tx.commit()?;
        Ok(v)
    }
}

// ================================================================= Abgleich

/// Ergebnis eines Abgleichs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// Lokal übernommene Einträge
    pub received: usize,
    /// Hochgeladene Einträge
    pub sent: usize,
    /// Lokal und auf dem Server geändert (lokaler Stand gewinnt)
    pub conflicts: usize,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut parts = vec![
            format!("{} empfangen", crate::util::fmt_count(self.received as u64)),
            format!("{} gesendet", crate::util::fmt_count(self.sent as u64)),
        ];
        if self.conflicts > 0 {
            parts.push(format!(
                "{} Konflikt(e), lokaler Stand behalten",
                self.conflicts
            ));
        }
        parts.join(", ")
    }
}

fn kind_order(k: &str) -> u8 {
    match k {
        "c" => 0,
        "t" => 1,
        "p" => 2,
        _ => 3,
    }
}

/// Ein kompletter Abgleich: abholen, übernehmen, hochladen.
pub fn run(db: &mut Db, server: &mut dyn Server, client: &str) -> Result<Report> {
    let ident = server.identity();
    if db.setting(KEY_SERVER).as_deref() != Some(ident.as_str()) {
        // Anderer Server: alles neu abgleichen
        db.sync_reset()?;
        db.set_setting(KEY_SERVER, &ident)?;
        db.set_setting(KEY_VERSION, "0")?;
    }
    let since: i64 = db
        .setting(KEY_VERSION)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut pulled = server.pull(since)?;
    let max_version = pulled.iter().map(|r| r.version).fold(since, i64::max);
    pulled.sort_by_key(|r| (kind_order(&r.kind), r.version));

    let mut state = db.sync_state()?;
    let mut report = Report::default();

    // 1. Abholen und übernehmen (eine Transaktion)
    let local = snapshot(db)?;
    let mut seen: Vec<(String, i64)> = Vec::new();
    db.sync_begin()?;
    let step = (|| -> Result<()> {
        for r in &pulled {
            // Kaputte oder unbekannte Einträge (z. B. neuere Programmversion) überspringen
            let Ok(server_item) = Item::from_json(&r.kind, &r.data) else {
                continue;
            };
            let id = server_item.id();
            let sh = server_item.hash();
            match local.get(&id) {
                None => {
                    if matches!(server_item, Item::Photo { .. }) {
                        continue; // Foto gibt es auf diesem PC nicht
                    }
                    let h = apply(db, &server_item, &[])?;
                    report.received += 1;
                    seen.push((id, h));
                }
                Some(l) => {
                    let lh = l.item.hash();
                    if lh == sh {
                        seen.push((id, sh));
                        continue;
                    }
                    match state.get(&id) {
                        // Lokal unverändert → Server-Stand übernehmen
                        Some(&s) if s == lh => {
                            let h = apply(db, &server_item, &l.ids)?;
                            report.received += 1;
                            seen.push((id, h));
                        }
                        // Erster Abgleich → zusammenführen
                        None => {
                            let m = merge(&l.item, &server_item);
                            if m.hash() != lh {
                                apply(db, &m, &l.ids)?;
                                report.received += 1;
                            }
                            seen.push((id, sh));
                        }
                        // Beidseitig geändert → lokal gewinnt (wird gleich hochgeladen)
                        Some(_) => report.conflicts += 1,
                    }
                }
            }
        }
        Ok(())
    })();
    match step {
        Ok(()) => db.sync_commit()?,
        Err(e) => {
            db.sync_rollback();
            return Err(e);
        }
    }
    db.sync_save_state(&seen)?;
    state.extend(seen);

    // 2. Lokale Änderungen hochladen
    let local = snapshot(db)?;
    let mut out: Vec<(Remote, i64)> = Vec::new();
    for (id, l) in &local {
        let h = l.item.hash();
        if state.get(id) == Some(&h) {
            continue;
        }
        // Fotos ohne Zuordnungen nur senden, wenn sie früher welche hatten
        if let Item::Photo { meta, .. } = &l.item {
            if meta.is_empty() && !state.contains_key(id) {
                continue;
            }
        }
        out.push((
            Remote {
                id: id.clone(),
                kind: l.item.kind().to_string(),
                data: l.item.to_json(),
                version: 0,
            },
            h,
        ));
    }
    if !out.is_empty() {
        out.sort_by_key(|(r, _)| (kind_order(&r.kind), r.id.clone()));
        let items: Vec<Remote> = out.iter().map(|(r, _)| r.clone()).collect();
        server.push(&items, client)?;
        let rows: Vec<(String, i64)> = out.into_iter().map(|(r, h)| (r.id, h)).collect();
        report.sent = rows.len();
        db.sync_save_state(&rows)?;
    }
    // Eigene Einträge werden beim nächsten Mal noch einmal abgeholt (harmlos:
    // gleicher Hash) – so geht nichts verloren, was andere zwischendurch hochgeladen haben.
    db.set_setting(KEY_VERSION, &max_version.to_string())?;
    db.set_setting(KEY_LAST, &crate::util::now_string())?;
    Ok(report)
}

/// Abgleich mit den gespeicherten Einstellungen (eigene DB-Verbindung, z. B. im Hintergrund).
pub fn sync_library(db_path: &Path) -> Result<Report> {
    let mut db = Db::open(db_path)?;
    let cfg = SyncConfig::load(&db);
    if !cfg.is_complete() {
        bail!("Synchronisierung ist nicht eingerichtet");
    }
    let pw = load_password(&cfg)?.unwrap_or_default();
    let mut server = MySqlServer::connect(&cfg, &pw)?;
    run(&mut db, &mut server, &client_name())
}

/// Verbindung prüfen; liefert die Anzahl Einträge auf dem Server.
pub fn test_connection(cfg: &SyncConfig, password: &str) -> Result<u64> {
    MySqlServer::connect(cfg, password)?.count()
}

// ================================================================= Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewPhoto;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Server im Speicher; mehrere „PCs“ teilen sich denselben.
    #[derive(Clone, Default)]
    struct MemServer {
        inner: Rc<RefCell<(i64, BTreeMap<String, Remote>)>>,
    }

    impl Server for MemServer {
        fn identity(&self) -> String {
            "mem".into()
        }
        fn pull(&mut self, since: i64) -> Result<Vec<Remote>> {
            let s = self.inner.borrow();
            let mut v: Vec<Remote> =
                s.1.values()
                    .filter(|r| r.version > since)
                    .cloned()
                    .collect();
            v.sort_by_key(|r| r.version);
            Ok(v)
        }
        fn push(&mut self, items: &[Remote], _client: &str) -> Result<i64> {
            let mut s = self.inner.borrow_mut();
            s.0 += 1;
            let v = s.0;
            for it in items {
                s.1.insert(
                    it.id.clone(),
                    Remote {
                        version: v,
                        ..it.clone()
                    },
                );
            }
            Ok(v)
        }
    }

    fn photo(dir: &str, name: &str, size: u64) -> NewPhoto {
        NewPhoto {
            path: format!("{dir}/{name}"),
            dir: dir.into(),
            name: name.into(),
            size,
            mtime: 0,
            date: "2024-05-01 12:00:00".into(),
            date_exif: true,
            camera: None,
            lens: None,
            width: Some(100),
            height: Some(80),
            orientation: 1,
            gps: None,
        }
    }

    /// PC mit denselben Fotos, aber anderem Ordner (anderer Laufwerksbuchstabe o. Ä.).
    fn pc(root: &str) -> (Db, Vec<i64>) {
        let mut db = Db::open_in_memory().unwrap();
        let r = db.add_root(Path::new(root)).unwrap();
        db.upsert_photos(
            r,
            &[
                photo(root, "IMG_1.jpg", 100),
                photo(root, "IMG_2.jpg", 200),
                photo(root, "IMG_3.jpg", 300),
            ],
        )
        .unwrap();
        let ids = db
            .query_ids(&crate::db::Filter {
                sort: crate::db::SortOrder::Name,
                ..Default::default()
            })
            .unwrap();
        (db, ids)
    }

    fn meta(db: &Db, id: i64) -> crate::db::Photo {
        db.get_photos(&[id]).unwrap().remove(0)
    }

    fn cat_names(db: &Db, id: i64) -> Vec<String> {
        let cats = db.categories().unwrap();
        let mut v: Vec<String> = meta(db, id)
            .categories
            .iter()
            .filter_map(|c| cats.iter().find(|x| x.id == *c).map(|x| x.name.clone()))
            .collect();
        v.sort();
        v
    }

    /// Schreibt einen Testeintrag in den echten Schlüsselbund und löscht ihn wieder:
    /// `cargo test -- --ignored keyring_roundtrip`
    #[test]
    #[ignore]
    fn keyring_roundtrip() {
        let c = SyncConfig {
            host: "phototool-test.invalid".into(),
            user: "test".into(),
            ..Default::default()
        };
        save_password(&c, "geheim-123").unwrap();
        assert_eq!(load_password(&c).unwrap().as_deref(), Some("geheim-123"));
        delete_password(&c);
        assert_eq!(load_password(&c).unwrap(), None);
    }

    /// Echter Verbindungsversuch, z. B. gegen einen öffentlichen Server:
    /// `PT_HOST=… PT_PORT=… PT_USER=… PT_DB=… PT_TLS=verify cargo test -- --ignored live_connect --nocapture`
    #[test]
    #[ignore]
    fn live_connect() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let c = SyncConfig {
            host: env("PT_HOST"),
            port: env("PT_PORT").parse().unwrap_or(3306),
            user: env("PT_USER"),
            database: env("PT_DB"),
            tls: TlsMode::from_key(&env("PT_TLS")),
            ..Default::default()
        };
        match test_connection(&c, &env("PT_PASS")) {
            Ok(n) => println!("ERGEBNIS: verbunden, {n} Einträge"),
            Err(e) => println!("ERGEBNIS: {e:#}"),
        }
    }

    #[test]
    fn unreachable_server_errors() {
        let c = SyncConfig {
            host: "127.0.0.1".into(),
            port: 1,
            user: "x".into(),
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let e = test_connection(&c, "pw").unwrap_err();
        assert!(
            format!("{e:#}").contains("Keine Verbindung zu 127.0.0.1:1"),
            "{e:#}"
        );
        assert!(t.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn config_roundtrip() {
        let c = SyncConfig {
            enabled: true,
            host: "nas.local".into(),
            port: 3307,
            user: "foto".into(),
            database: "phototool".into(),
            interval_min: 10,
            tls: TlsMode::NoVerify,
            ca_file: r"C:\Zert\ca.pem".into(),
        };
        assert_eq!(SyncConfig::parse(&c.to_setting()), c);
        // Ältere Einstellungen ohne „tls“: verschlüsselt mit Prüfung
        assert_eq!(SyncConfig::parse("host=x").tls, TlsMode::Verify);
        for m in TlsMode::ALL {
            assert_eq!(TlsMode::from_key(m.key()), m);
        }
        assert_eq!(c.ident(), "foto@nas.local:3307/phototool");
        assert!(c.is_complete());
        assert!(!SyncConfig {
            database: "x; DROP".into(),
            ..c
        }
        .is_complete());
    }

    #[test]
    fn json_roundtrip() {
        let items = [
            Item::Cat {
                name: "Urlaub".into(),
                hotkey: Some(1),
            },
            Item::Tag {
                name: "Katze".into(),
                parent: Some("Tiere".into()),
            },
            Item::Place {
                name: "Nürburgring".into(),
                lat: 50.3356,
                lon: 6.9475,
            },
            Item::Photo {
                key: photo_key("IMG_1.JPG", 100, "2024"),
                meta: SyncPhoto {
                    categories: vec!["Tiere".into(), "urlaub".into()],
                    tags: vec!["Katze".into()],
                    rating: 4,
                    label: 2,
                    place: None,
                    pos: Some((1.5, 2.5)),
                },
            },
        ];
        for it in items {
            let back = Item::from_json(&it.kind().to_string(), &it.to_json()).unwrap();
            assert_eq!(back, it);
            assert_eq!(back.hash(), it.hash());
        }
        // Groß-/Kleinschreibung ändert weder ID noch Hash
        let a = Item::Cat {
            name: "Urlaub".into(),
            hotkey: None,
        };
        let b = Item::Cat {
            name: "URLAUB".into(),
            hotkey: None,
        };
        assert_eq!((a.id(), a.hash()), (b.id(), b.hash()));
        assert!(Item::from_json("x", "{}").is_err());
        assert!(Item::from_json("c", "kaputt").is_err());
    }

    #[test]
    fn two_pcs() {
        let server = MemServer::default();
        let (mut a, ia) = pc("C:/Fotos");
        let (mut b, ib) = pc("D:/Bilder");

        // PC A: Kategorie mit Unterkategorie, Sterne, Farbe, Ort
        let tiere = a.create_category("Tiere").unwrap();
        let katze = a.resolve_subcategory("Tiere/Katze").unwrap().id;
        a.set_tag(&ia[..1], katze, true).unwrap();
        a.set_rating(&ia[..1], 4).unwrap();
        a.set_label(&ia[1..2], 3).unwrap();
        let ring = a.create_place("Nürburgring", 50.33, 6.94).unwrap();
        a.assign_place(&ia[2..3], ring).unwrap();
        let r = run(&mut a, &mut server.clone(), "A").unwrap();
        assert_eq!(r.received, 0);
        assert!(r.sent >= 6, "{r:?}");

        // PC B bekommt alles – trotz anderer Pfade
        let r = run(&mut b, &mut server.clone(), "B").unwrap();
        assert!(r.received >= 6, "{r:?}");
        assert_eq!(r.sent, 0, "nichts Neues zurückschicken: {r:?}");
        assert_eq!(cat_names(&b, ib[0]), ["Tiere"]);
        let m0 = meta(&b, ib[0]);
        assert_eq!(m0.rating, 4);
        assert_eq!(m0.tags.len(), 1);
        assert_eq!(
            b.tag_by_name("katze").unwrap().unwrap().parent,
            b.category_by_name("Tiere").unwrap().map(|c| c.id)
        );
        assert_eq!(meta(&b, ib[1]).label, 3);
        let m2 = meta(&b, ib[2]);
        assert!(m2.gps_manual);
        assert_eq!(b.places().unwrap()[0].name, "Nürburgring");
        assert_eq!(b.categories().unwrap()[0].hotkey, Some(1));

        // Zweiter Lauf: nichts mehr zu tun
        assert_eq!(run(&mut a, &mut server.clone(), "A").unwrap().sent, 0);
        assert_eq!(run(&mut b, &mut server.clone(), "B").unwrap().sent, 0);

        // B entfernt die Unterkategorie und ändert Sterne → A übernimmt
        let katze_b = b.tag_by_name("Katze").unwrap().unwrap().id;
        b.set_tag(&ib[..1], katze_b, false).unwrap();
        b.set_rating(&ib[..1], 2).unwrap();
        assert_eq!(run(&mut b, &mut server.clone(), "B").unwrap().sent, 1);
        let r = run(&mut a, &mut server.clone(), "A").unwrap();
        assert_eq!(r.received, 1, "{r:?}");
        assert!(meta(&a, ia[0]).tags.is_empty());
        assert_eq!(meta(&a, ia[0]).rating, 2);
        let _ = tiere;

        // Konflikt: beide ändern Foto 2 → jeder behält zunächst seins, der
        // zuletzt hochladende Stand setzt sich beim nächsten Abgleich durch
        a.set_rating(&ia[1..2], 5).unwrap();
        b.set_rating(&ib[1..2], 1).unwrap();
        run(&mut a, &mut server.clone(), "A").unwrap();
        let r = run(&mut b, &mut server.clone(), "B").unwrap();
        assert_eq!(r.conflicts, 1);
        assert_eq!(meta(&b, ib[1]).rating, 1);
        run(&mut a, &mut server.clone(), "A").unwrap();
        assert_eq!(meta(&a, ia[1]).rating, 1);
    }

    #[test]
    fn first_contact_merges() {
        let server = MemServer::default();
        let (mut a, ia) = pc("C:/Fotos");
        let (mut b, ib) = pc("D:/Bilder");
        let urlaub = a.create_category("Urlaub").unwrap();
        a.toggle_category(&ia[..1], urlaub).unwrap();
        a.set_rating(&ia[..1], 2).unwrap();
        // B hat schon vorher eigenständig sortiert
        let familie = b.create_category("Familie").unwrap();
        b.toggle_category(&ib[..1], familie).unwrap();
        b.set_rating(&ib[..1], 5).unwrap();

        run(&mut a, &mut server.clone(), "A").unwrap();
        run(&mut b, &mut server.clone(), "B").unwrap();
        run(&mut a, &mut server.clone(), "A").unwrap();
        for (db, id) in [(&a, ia[0]), (&b, ib[0])] {
            assert_eq!(cat_names(db, id), ["Familie", "Urlaub"]);
            assert_eq!(meta(db, id).rating, 5);
        }
        // Beide hatten Taste „1“ vergeben: Jeder PC behält seine, kein Hin und Her
        let key = |db: &Db, n: &str| db.category_by_name(n).unwrap().unwrap().hotkey;
        assert_eq!(key(&a, "Urlaub"), Some(1));
        assert_eq!(key(&b, "Familie"), Some(1));
        for _ in 0..2 {
            assert_eq!(run(&mut a, &mut server.clone(), "A").unwrap().sent, 0);
            assert_eq!(run(&mut b, &mut server.clone(), "B").unwrap().sent, 0);
        }
        assert_eq!(key(&a, "Urlaub"), Some(1));
        assert_eq!(key(&b, "Familie"), Some(1));
    }

    #[test]
    fn other_server_resets_state() {
        let (mut a, ia) = pc("C:/Fotos");
        let c = a.create_category("X").unwrap();
        a.toggle_category(&ia[..1], c).unwrap();
        let s1 = MemServer::default();
        assert_eq!(run(&mut a, &mut s1.clone(), "A").unwrap().sent, 2);
        // Neuer, leerer Server (andere Kennung): alles erneut hochladen
        struct Other(MemServer);
        impl Server for Other {
            fn identity(&self) -> String {
                "anderer".into()
            }
            fn pull(&mut self, s: i64) -> Result<Vec<Remote>> {
                self.0.pull(s)
            }
            fn push(&mut self, i: &[Remote], c: &str) -> Result<i64> {
                self.0.push(i, c)
            }
        }
        let mut s2 = Other(MemServer::default());
        assert_eq!(run(&mut a, &mut s2, "A").unwrap().sent, 2);
    }
}
