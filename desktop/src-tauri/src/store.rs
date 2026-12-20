use crate::engine::{FIELDS, Row};
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;
type DbResult<T> = Result<T, Box<dyn std::error::Error>>;

pub fn open(path: &Path) -> DbResult<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY, data TEXT NOT NULL);",
    )?;
    Ok(db)
}

pub fn save(db: &Connection, row: &Row) -> DbResult<i64> {
    db.execute(
        "INSERT INTO runs(data) VALUES (?1)",
        [serde_json::to_string(row)?],
    )?;
    Ok(db.last_insert_rowid())
}

// IDs in CSV data are untrusted. Always bind the SQLite primary key and
// replace any embedded id, just as the history list does.
pub fn reference(db: &Connection, id: i64) -> DbResult<Row> {
    let data: String = db
        .query_row("SELECT data FROM runs WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or("The selected reference no longer exists.")?;
    let mut row: Row = serde_json::from_str(&data)?;
    row.insert("id".into(), id.to_string());
    Ok(row)
}

pub fn list(db: &Connection, limit: i64) -> DbResult<Vec<Row>> {
    let mut stmt = db.prepare("SELECT id,data FROM runs ORDER BY id DESC LIMIT ?1")?;
    let mut rows = stmt.query([limit])?;
    let mut result = vec![];
    while let Some(item) = rows.next()? {
        let mut row: Row = serde_json::from_str(&item.get::<_, String>(1)?)?;
        row.insert("id".into(), item.get::<_, i64>(0)?.to_string());
        result.push(row);
    }
    Ok(result)
}

fn csv_fields() -> impl Iterator<Item = &'static str> {
    FIELDS.split_whitespace().chain(["scenario", "trace"])
}

pub fn export(db: &Connection, path: &Path) -> DbResult<()> {
    let temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    let mut out = csv::Writer::from_writer(temp);
    let fields: Vec<_> = csv_fields().collect();
    out.write_record(&fields)?;
    let mut stmt = db.prepare("SELECT data FROM runs ORDER BY id")?;
    let mut rows = stmt.query([])?;
    while let Some(item) = rows.next()? {
        let row: Row = serde_json::from_str(&item.get::<_, String>(0)?)?;
        out.write_record(fields.iter().map(|k| {
            let val = row.get(*k).map(String::as_str).unwrap_or("");
            if val.trim_start().starts_with(['=', '+', '-', '@']) {
                format!("'{val}")
            } else {
                val.into()
            }
        }))?;
    }
    let temp = out.into_inner()?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_RECORD: u64 = 128 * 1024;

// Bound the parser's input before it builds a complete record. Use the CSV
// byte position, since buffering can read ahead and quoted fields span lines.
struct CsvInput {
    file: std::fs::File,
    consumed: u64,
    limit: u64,
}

impl std::io::Read for CsvInput {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let remaining = (self.limit - self.consumed) as usize;
        if remaining == 0 {
            return Err(std::io::Error::other("CSV size limit exceeded."));
        }
        let n = buf.len().min(remaining);
        let read = self.file.read(&mut buf[..n])?;
        self.consumed += read as u64;
        Ok(read)
    }
}

fn next_record(
    reader: &mut csv::Reader<CsvInput>,
    record: &mut csv::StringRecord,
) -> DbResult<bool> {
    let limit = (reader.position().byte() + MAX_RECORD).min(MAX_FILE);
    // Allow one byte of lookahead to distinguish EOF from a truncated record.
    reader.get_mut().limit = limit + 1;
    let found = reader.read_record(record)?;
    if reader.position().byte() > limit {
        return Err("CSV exceeds 32 MiB or a record exceeds 128 KiB.".into());
    }
    Ok(found)
}

pub fn import(db: &mut Connection, path: &Path) -> DbResult<usize> {
    // Opening a named pipe for reading can block before metadata is checked.
    if !std::fs::metadata(path)?.is_file() {
        return Err("Choose a regular CSV file.".into());
    }
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE {
        return Err("Choose a regular CSV file up to 32 MiB.".into());
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(CsvInput {
            file,
            consumed: 0,
            limit: 0,
        });
    let mut keys = csv::StringRecord::new();
    next_record(&mut reader, &mut keys)?;
    let mut seen = std::collections::HashSet::new();
    if keys.len() > 64
        || keys
            .iter()
            .any(|k| k.trim().is_empty() || !seen.insert(k.trim().to_ascii_lowercase()))
    {
        return Err("Use at most 64 unique, nonempty CSV column names.".into());
    }
    let columns: Vec<_> = keys
        .iter()
        .enumerate()
        .filter(|(_, key)| csv_fields().any(|field| field == *key))
        .collect();
    if !["time", "device", "cable", "status"]
        .iter()
        .all(|key| keys.iter().any(|k| k == *key))
    {
        return Err("Choose a CopperBench results CSV.".into());
    }
    let tx = db.transaction()?;
    let mut count = 0;
    let mut record = csv::StringRecord::new();
    while next_record(&mut reader, &mut record)? {
        if count == 50_000 {
            return Err("Import up to 50,000 rows at a time.".into());
        }
        let row: Row = columns
            .iter()
            .map(|&(i, k)| (k.into(), record[i].into()))
            .collect();
        if ["time", "device", "cable"]
            .iter()
            .any(|k| row[*k].trim().is_empty())
        {
            return Err("Incomplete CSV row.".into());
        }
        if !matches!(
            row["status"].as_str(),
            "PASS" | "CHECK" | "REVIEW" | "LIMITED" | "INCONCLUSIVE" | "FAIL"
        ) {
            return Err("Unknown CSV result status.".into());
        }
        save(&tx, &row)?;
        count += 1;
    }
    tx.commit()?;
    Ok(count)
}

#[test]
fn reference_uses_the_primary_key_even_when_timestamps_and_payload_ids_collide() {
    let db = open(Path::new(":memory:")).unwrap();
    for label in ["First", "Second"] {
        let row = Row::from([
            ("id".into(), "77".into()),
            ("cable".into(), label.into()),
            ("time".into(), "2026-01-01T00:00:00Z".into()),
        ]);
        save(&db, &row).unwrap();
    }
    let first = reference(&db, 1).unwrap();
    assert_eq!(first["id"], "1");
    assert_eq!(first["cable"], "First");
    assert_eq!(reference(&db, 2).unwrap()["cable"], "Second");
    assert!(reference(&db, 77).is_err());
}

#[test]
fn legacy_details_survive_new_runs_without_being_collected_or_exported() {
    use crate::engine::{Request, simulate};
    use std::{sync::atomic::AtomicBool, time::Duration};

    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("existing.sqlite3");
    let csv = tmp.path().join("v1.csv");
    // Seed both historical row formats independently of the current writer.
    let old = Connection::open(&file).unwrap();
    old.execute_batch(
        r#"
        CREATE TABLE runs(id INTEGER PRIMARY KEY, data TEXT NOT NULL);
        INSERT INTO runs VALUES(7, '{"time":"2026","device":"demo","cable":"Old","status":"PASS"}');
    "#,
    )
    .unwrap();
    let legacy = serde_json::json!({
        "time":"2026", "device":"demo", "cable":"Existing", "status":"PASS",
        "category":"Cat 6", "length":"2.50", "length_unit":"m", "room":"Office",
        "wall_jack":"A07", "patch_panel":"P01", "end_a":"Desk", "end_b":"Rack"
    });
    old.execute("INSERT INTO runs VALUES(8, ?1)", [legacy.to_string()])
        .unwrap();
    drop(old);

    let db = open(&file).unwrap();
    // Older clients may still send extra fields. Ignore them at deserialization.
    let req: Request = serde_json::from_value(serde_json::json!({
        "device":"demo", "label":"New", "target":1000, "full":true,
        "scenario":"healthy", "server":"", "metadata":{"room":"Private","status":"CHECK"}
    }))
    .unwrap();
    let row = simulate(
        &req,
        &AtomicBool::new(false),
        &|event| {
            assert!(event["data"].get("room").is_none());
            Ok(())
        },
        Duration::ZERO,
    )
    .unwrap();
    assert_eq!(row["status"], "PASS");
    assert_eq!(save(&db, &row).unwrap(), 9);
    drop(db);

    let db = open(&file).unwrap();
    let rows = list(&db, 10).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["cable"], "New");
    assert_eq!(rows[2]["cable"], "Old");
    assert!(!rows[0].contains_key("room"));
    let mut expected_row: Row = serde_json::from_value(legacy.clone()).unwrap();
    expected_row.insert("id".into(), "8".into());
    assert_eq!(rows[1], expected_row);
    assert_eq!(reference(&db, 8).unwrap(), expected_row);
    let stored: String = db
        .query_row("SELECT data FROM runs WHERE id = 8", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, legacy.to_string());
    export(&db, &csv).unwrap();
    let mut reader = csv::Reader::from_path(&csv).unwrap();
    let expected: Vec<_> = FIELDS
        .split_whitespace()
        .chain(["scenario", "trace"])
        .collect();
    assert!(reader.headers().unwrap().iter().eq(expected));
    assert!(!std::fs::read_to_string(&csv).unwrap().contains("Office"));
}

#[test]
fn reopen_csv_and_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("db");
    let csv = tmp.path().join("runs.csv");
    let db = open(&file).unwrap();
    let row = Row::from([
        ("cable".into(), "Desk, A".into()),
        ("device".into(), "demo".into()),
        ("time".into(), "2026".into()),
        ("status".into(), "PASS".into()),
        ("received".into(), "0".into()),
    ]);
    save(&db, &row).unwrap();
    drop(db);
    export(&open(&file).unwrap(), &csv).unwrap();
    let mut db = open(Path::new(":memory:")).unwrap();
    assert_eq!(import(&mut db, &csv).unwrap(), 1);
    let rows = list(&db, 10).unwrap();
    assert_eq!(rows[0]["received"], "0");
    assert_eq!(rows[0]["upload_mbps"], "");
    assert_eq!(rows[0]["cable"], "Desk, A");
    std::fs::write(&csv, "time,device,cable,status\n1,test,new,PASS\nbroken").unwrap();
    assert!(import(&mut db, &csv).is_err());
    assert_eq!(list(&db, 10).unwrap().len(), 1);
}

#[test]
fn reject_invalid_csv_without_partial_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("import.csv");
    let header = "time,device,cable,status";
    let row = "1,en7,Desk,PASS";
    let extra = (1..=61).map(|n| format!(",field{n}")).collect::<String>();
    let cases = [
        ("duplicate", format!("{header},status\n{row},CHECK")),
        (
            "invalid verdict",
            format!("{header}\n{row}\n2,en7,Desk,UNVERIFIED"),
        ),
        ("columns", format!("{header}{extra}\n{row}{extra}")),
        (
            "record bytes",
            format!(
                "{header}\n{row}\n2,en7,\"{}\n{}\",PASS",
                "A".repeat(65536),
                "B".repeat(65536)
            ),
        ),
        (
            "records",
            format!("{header}\n{}", format!("{row}\n").repeat(50_001)),
        ),
    ];
    let mut accepted = Vec::new();
    for (name, data) in cases {
        let mut db = open(Path::new(":memory:")).unwrap();
        std::fs::write(&path, data).unwrap();
        if import(&mut db, &path).is_ok() {
            accepted.push(name);
        } else {
            assert!(list(&db, 1).unwrap().is_empty(), "{name}");
        }
    }
    assert!(accepted.is_empty(), "accepted invalid cases: {accepted:?}");
}

#[test]
fn only_import_known_fields_from_legacy_csv() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("import.csv");
    let mut db = open(Path::new(":memory:")).unwrap();
    std::fs::write(&path,"time,device,cable,status,trace,scenario,room,id\r\n1,demo,\"Desk, A\",FAIL,\"1,2\",loss,Private,99").unwrap();
    assert_eq!(import(&mut db, &path).unwrap(), 1);
    let row = reference(&db, 1).unwrap();
    assert_eq!(row["trace"], "1,2");
    assert_eq!(row["scenario"], "loss");
    assert_eq!(row["status"], "FAIL");
    assert!(!row.contains_key("room"));
    let data: String = db
        .query_row("SELECT data FROM runs", [], |r| r.get(0))
        .unwrap();
    assert!(!data.contains("\"id\""));
}

#[test]
fn oversized_csv_is_rejected_even_with_valid_rows() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("import.csv");
    let mut db = open(Path::new(":memory:")).unwrap();
    let mut file = std::fs::File::create(&path).unwrap();
    writeln!(file, "time,device,cable,status,other").unwrap();
    let data = "a".repeat(65536);
    for _ in 0..512 {
        writeln!(file, "1,en7,A,PASS,{data}").unwrap();
    }
    drop(file);
    assert!(import(&mut db, &path).is_err());
    assert!(list(&db, 1).unwrap().is_empty());
}

#[test]
fn csv_record_boundary_includes_unterminated_last_row() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("import.csv");
    let mut db = open(Path::new(":memory:")).unwrap();
    let prefix = "1,en7,A,CHECK,";
    let data = format!(
        "time,device,cable,status,other\n{prefix}{}",
        "a".repeat(MAX_RECORD as usize - prefix.len())
    );
    std::fs::write(&path, &data).unwrap();
    assert_eq!(import(&mut db, &path).unwrap(), 1);
    std::fs::write(&path, data + "x").unwrap();
    assert!(import(&mut db, &path).is_err());
    assert_eq!(list(&db, 10).unwrap().len(), 1);
}
