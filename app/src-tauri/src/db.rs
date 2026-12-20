//! Product database: what was installed, when, where, and which files it added (for uninstall).

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use base64::Engine;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;

use crate::engine::{content_folder, long_path};

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS products (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             archive TEXT NOT NULL,
             installed_at INTEGER NOT NULL,
             library TEXT NOT NULL,
             folders TEXT NOT NULL,
             existing_count INTEGER NOT NULL,
             thumbnail BLOB
         );
         CREATE TABLE IF NOT EXISTS product_files (
             product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
             rel TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS product_files_by_product ON product_files(product_id);
         CREATE INDEX IF NOT EXISTS product_files_by_rel ON product_files(rel COLLATE NOCASE);
         -- Files a product needs that were in the library before it, e.g. shared with another product.
         CREATE TABLE IF NOT EXISTS product_existing (
             product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
             rel TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS product_existing_by_product ON product_existing(product_id);
         CREATE INDEX IF NOT EXISTS product_existing_by_rel ON product_existing(rel COLLATE NOCASE);",
    )?;
    Ok(c)
}

pub fn same_dir(a: &str, b: &str) -> bool {
    a == b || matches!((Path::new(a).canonicalize(), Path::new(b).canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// All the ways this library folder is written in the list ("D:\Lib", "D:\Lib\"), as a JSON array for SQL.
fn spellings(c: &Connection, library: &str) -> rusqlite::Result<String> {
    let all: Vec<String> = c.prepare("SELECT DISTINCT library FROM products")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(serde_json::json!(all.into_iter().filter(|l| l.eq_ignore_ascii_case(library) || same_dir(l, library)).collect::<Vec<_>>()).to_string())
}

pub struct NewProduct<'a> {
    pub name: &'a str,
    pub archive: &'a str,
    pub installed_at: i64,
    pub library: &'a str,
    pub folders: Vec<String>,
    pub existing: usize,
    pub thumbnail: Option<&'a [u8]>,
    pub files: &'a [String],
    /// Empty for products saved before these were recorded, even when `existing` isn't 0.
    pub existing_files: &'a [String],
}

/// Returns the id of the product in the list.
pub fn add_product(c: &mut Connection, p: &NewProduct) -> rusqlite::Result<i64> {
    let tx = c.transaction()?;
    let listed: Option<i64> = tx
        .query_row(
            "SELECT id FROM products WHERE (archive = ?1 OR name = ?2) AND library IN (SELECT value FROM json_each(?3)) ORDER BY id LIMIT 1",
            params![p.archive, p.name, spellings(&tx, p.library)?], |r| r.get(0),
        )
        .optional()?;
    let id = match listed {
        // Installed again without adding anything: no second entry, but remember which files it needs.
        Some(id) if p.files.is_empty() => {
            add_missing_files(&tx, id, p)?;
            id
        }
        _ => insert(&tx, p)?,
    };
    tx.commit()?;
    Ok(id)
}

/// Completes a product whose install was cut off. Files it added before stay its own. Returns its id.
pub fn finish_product(c: &mut Connection, id: i64, p: &NewProduct) -> rusqlite::Result<i64> {
    let tx = c.transaction()?;
    let listed = tx.execute(
        "UPDATE products SET name = ?2, folders = ?3, thumbnail = ?4 WHERE id = ?1",
        params![id, p.name, p.folders.join("\n"), p.thumbnail],
    )?;
    let id = if listed == 0 {
        insert(&tx, p)? // uninstalled meanwhile
    } else {
        add_missing_files(&tx, id, p)?;
        tx.execute("UPDATE products SET existing_count = (SELECT COUNT(*) FROM product_existing WHERE product_id = ?1) WHERE id = ?1", [id])?;
        id
    };
    tx.commit()?;
    Ok(id)
}

/// Adds the files that aren't listed for the product yet.
fn add_missing_files(tx: &Connection, id: i64, p: &NewProduct) -> rusqlite::Result<()> {
    for (table, files) in [("product_files", p.files), ("product_existing", p.existing_files)] {
        let mut stmt = tx.prepare(&format!(
            "INSERT INTO {table} (product_id, rel) SELECT ?1, ?2
             WHERE NOT EXISTS (SELECT 1 FROM product_files WHERE product_id = ?1 AND rel = ?2 COLLATE NOCASE)
               AND NOT EXISTS (SELECT 1 FROM product_existing WHERE product_id = ?1 AND rel = ?2 COLLATE NOCASE)"
        ))?;
        for f in files {
            stmt.execute(params![id, f])?;
        }
    }
    Ok(())
}

fn insert(tx: &Connection, p: &NewProduct) -> rusqlite::Result<i64> {
    tx.execute(
        "INSERT INTO products (name, archive, installed_at, library, folders, existing_count, thumbnail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![p.name, p.archive, p.installed_at, p.library, p.folders.join("\n"), p.existing as i64, p.thumbnail],
    )?;
    let id = tx.last_insert_rowid();
    for (table, files) in [("product_files", p.files), ("product_existing", p.existing_files)] {
        let mut stmt = tx.prepare(&format!("INSERT INTO {table} (product_id, rel) VALUES (?1, ?2)"))?;
        for f in files {
            stmt.execute(params![id, f])?;
        }
    }
    Ok(id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub id: i64,
    pub name: String,
    pub archive: String,
    pub installed_at: i64,
    pub library: String,
    pub folders: Vec<String>,
    pub file_count: i64,
    pub existing_count: i64,
    /// data: URL, ready for an <img src>.
    pub thumbnail: Option<String>,
}

pub fn jpeg_url(b: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))
}

pub fn list_products(c: &Connection) -> rusqlite::Result<Vec<Product>> {
    let mut stmt = c.prepare(
        "SELECT p.id, p.name, p.archive, p.installed_at, p.library, p.folders, p.existing_count, p.thumbnail,
                (SELECT COUNT(*) FROM product_files f WHERE f.product_id = p.id)
         FROM products p ORDER BY p.installed_at DESC, p.id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let folders: String = r.get(5)?;
        let thumb: Option<Vec<u8>> = r.get(7)?;
        Ok(Product {
            id: r.get(0)?,
            name: r.get(1)?,
            archive: r.get(2)?,
            installed_at: r.get(3)?,
            library: r.get(4)?,
            folders: folders.lines().map(String::from).collect(),
            existing_count: r.get(6)?,
            thumbnail: thumb.map(|b| jpeg_url(&b)),
            file_count: r.get(8)?,
        })
    })?;
    let mut products = rows.collect::<rusqlite::Result<Vec<Product>>>()?;

    // Older versions also saved folders that only got an icon or readme, so leave those out here.
    let mut has_content: HashMap<(i64, String), bool> = HashMap::new();
    let mut stmt = c.prepare("SELECT product_id, rel FROM product_files WHERE rel NOT LIKE 'data\\%' AND rel NOT LIKE 'runtime\\%'")?;
    let mut files = stmt.query([])?;
    while let Some(r) = files.next()? {
        let rel: String = r.get(1)?;
        if let Some((dir, _)) = rel.rsplit_once('\\') {
            *has_content.entry((r.get(0)?, dir.to_string())).or_default() |= content_folder(&rel).is_some();
        }
    }
    for p in &mut products {
        // A folder without new files stays: its files were in the library already.
        p.folders.retain(|f| has_content.get(&(p.id, f.clone())).copied().unwrap_or(true));
    }
    Ok(products)
}

/// Library folder and files a product added.
pub fn product_files(c: &Connection, id: i64) -> rusqlite::Result<(String, Vec<String>)> {
    let library: String = c.query_row("SELECT library FROM products WHERE id = ?1", [id], |r| r.get(0))?;
    let mut stmt = c.prepare("SELECT rel FROM product_files WHERE product_id = ?1")?;
    let files = stmt.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok((library, files))
}

/// Deletes the files a product added, except those another product needs, and forgets the product. Returns how many files were deleted.
pub fn uninstall(c: &mut Connection, id: i64, delete: impl FnOnce(&[PathBuf]) -> Result<(), String>) -> Result<usize, String> {
    let text = |e: rusqlite::Error| e.to_string();
    let (library, files) = product_files(c, id).map_err(text)?;
    let root = Path::new(&library);
    // Without this, an unplugged drive looks like a product whose files are all gone.
    if !files.is_empty() && !root.is_dir() {
        return Err(format!("The library folder isn't available: {library}. Connect its drive and try again."));
    }
    let same_library = spellings(c, &library).map_err(text)?;
    // `table` is product_files or product_existing: the other products in this library that list the file f.rel.
    let others = |table: &str| format!(
        "FROM {table} o JOIN products q ON q.id = o.product_id
         WHERE o.rel = f.rel COLLATE NOCASE AND o.product_id <> ?1
           AND q.library IN (SELECT value FROM json_each(?2))"
    );
    let (owners, users) = (others("product_files"), others("product_existing"));
    let unused: Vec<String> = c
        .prepare(&format!("SELECT DISTINCT f.rel FROM product_files f WHERE f.product_id = ?1 AND NOT EXISTS (SELECT 1 {owners}) AND NOT EXISTS (SELECT 1 {users})"))
        .and_then(|mut s| s.query_map(params![id, same_library], |r| r.get(0))?.collect())
        .map_err(text)?;
    let paths: Vec<PathBuf> = unused.iter().map(|f| root.join(f)).filter(|p| long_path(p).is_file()).collect();
    if !paths.is_empty() {
        delete(&paths)?;
        remove_empty_folders(root, &paths);
    }
    let forget = |c: &mut Connection| {
        let tx = c.transaction()?;
        // A product that needs a kept file takes it over when no other owner remains, so the last one to go deletes it.
        let transfers: Vec<(i64, String)> = tx
            .prepare(&format!(
                "SELECT user, rel FROM (
                     SELECT (SELECT MIN(o.product_id) {users}) AS user, f.rel
                     FROM product_files f
                     WHERE f.product_id = ?1 AND NOT EXISTS (SELECT 1 {owners})
                 ) WHERE user IS NOT NULL"
            ))?
            .query_map(params![id, same_library], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if !transfers.is_empty() {
            let mut add_owner = tx.prepare(
                "INSERT INTO product_files (product_id, rel) SELECT ?1, ?2
                 WHERE NOT EXISTS (SELECT 1 FROM product_files WHERE product_id = ?1 AND rel = ?2 COLLATE NOCASE)",
            )?;
            let mut drop_existing = tx.prepare("DELETE FROM product_existing WHERE product_id = ?1 AND rel = ?2 COLLATE NOCASE")?;
            let mut dec_existing = tx.prepare("UPDATE products SET existing_count = MAX(0, existing_count - ?2) WHERE id = ?1")?;
            for (user, rel) in &transfers {
                add_owner.execute(params![user, rel])?;
                let removed = drop_existing.execute(params![user, rel])?;
                if removed > 0 {
                    dec_existing.execute(params![user, removed as i64])?;
                }
            }
        }
        tx.execute("DELETE FROM products WHERE id = ?1", [id])?;
        tx.commit()
    };
    forget(c).map_err(text)?;
    Ok(paths.len())
}

/// Removes the folders that deleted files were in, as far up as they are empty. `root` itself stays.
fn remove_empty_folders(root: &Path, deleted: &[PathBuf]) {
    let dirs: HashSet<&Path> = deleted.iter().filter_map(|p| p.parent()).collect();
    for dir in dirs {
        for d in dir.ancestors().take_while(|d| *d != root) {
            // Fails for a folder that isn't empty.
            if std::fs::remove_dir(long_path(d)).is_err() {
                break;
            }
        }
    }
}

/// Writes a copy of the whole product list to a file.
pub fn export(c: &Connection, to: &Path) -> rusqlite::Result<()> {
    c.execute("VACUUM INTO ?1", [to.to_string_lossy()]).map(|_| ())
}

/// Adds the products of an exported list that aren't in this one yet. Returns how many were added, and how many
/// were skipped because `is_library` refused their folder: uninstall deletes files there, so a list can't pick it.
pub fn import(c: &mut Connection, from: &Path, is_library: impl Fn(&str) -> bool) -> Result<(usize, usize), String> {
    let bad = |e: rusqlite::Error| format!("This isn't a Daztaller product list: {e}");
    let src = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(bad)?;
    type Row = (i64, String, String, i64, String, String, i64, Option<Vec<u8>>);
    let products: Vec<Row> = src
        .prepare("SELECT id, name, archive, installed_at, library, folders, existing_count, thumbnail FROM products")
        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))?.collect())
        .map_err(bad)?;

    // Read and check everything first, so a bad file changes nothing.
    let (mut new, mut skipped) = (Vec::new(), 0);
    for p in products {
        let known: bool = c
            .query_row("SELECT EXISTS(SELECT 1 FROM products WHERE archive = ?1 AND installed_at = ?2 AND name = ?3)", params![p.2, p.3, p.1], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if known {
            continue;
        }
        if !is_library(&p.4) {
            skipped += 1;
            continue;
        }
        let (_, files) = product_files(&src, p.0).map_err(bad)?;
        // Lists from older versions don't have this table.
        let existing: Vec<String> = if src.table_exists(None, "product_existing").map_err(bad)? {
            src.prepare("SELECT rel FROM product_existing WHERE product_id = ?1")
                .and_then(|mut s| s.query_map([p.0], |r| r.get(0))?.collect())
                .map_err(bad)?
        } else {
            vec![]
        };
        // Uninstall deletes these paths, so they must stay inside the library.
        if files.iter().chain(&existing).any(|f| !Path::new(f).components().all(|c| matches!(c, Component::Normal(_)))) {
            return Err("This product list has invalid file paths".into());
        }
        new.push((p, files, existing));
    }
    let tx = c.transaction().map_err(|e| e.to_string())?;
    for (p, files, existing_files) in &new {
        insert(&tx, &NewProduct {
            name: &p.1, archive: &p.2, installed_at: p.3, library: &p.4, folders: p.5.lines().map(String::from).collect(),
            existing: p.6 as usize, thumbnail: p.7.as_deref(), files, existing_files,
        }).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok((new.len(), skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_keeps_shared_files_when_the_library_is_written_differently() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("shared.dsf"), "x").unwrap();
        let lib = dir.path().display().to_string();
        let shared = ["shared.dsf".to_string()];
        let mut c = open(Path::new(":memory:")).unwrap();
        let product = |name, library, files, existing_files| NewProduct {
            name, archive: name, installed_at: 1, library, existing: 0, thumbnail: None, folders: vec![], files, existing_files,
        };
        add_product(&mut c, &product("A", &lib, &shared, &[])).unwrap();
        add_product(&mut c, &product("B", &format!("{lib}\\"), &[], &shared)).unwrap();
        assert_eq!(uninstall(&mut c, 1, |_| panic!("B still needs it")), Ok(0));
        // B took the file over.
        assert_eq!(uninstall(&mut c, 2, |p| { assert_eq!(p, [dir.path().join("shared.dsf")]); Ok(()) }), Ok(1));
    }

    #[test]
    fn uninstall_removes_only_empty_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let files = ["People\\G\\A\\a.duf", "People\\G\\A\\B\\b.duf", "data\\V\\c.dsf"].map(String::from);
        for f in files.iter().map(|f| root.join(f)).chain([root.join("data\\mine.dsf")]) {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        }
        let mut c = open(Path::new(":memory:")).unwrap();
        let id = add_product(&mut c, &NewProduct {
            name: "A", archive: "A", installed_at: 1, library: &root.display().to_string(), existing: 0, thumbnail: None, folders: vec![], files: &files, existing_files: &[],
        }).unwrap();
        uninstall(&mut c, id, |paths| { paths.iter().for_each(|p| std::fs::remove_file(p).unwrap()); Ok(()) }).unwrap();
        assert!(!root.join("People").exists() && !root.join("data\\V").exists() && root.join("data\\mine.dsf").exists());
    }

    #[test]
    fn list_leaves_out_folders_with_only_icons() {
        let mut c = open(Path::new(":memory:")).unwrap();
        let f = |s: &str| s.to_string();
        add_product(&mut c, &NewProduct {
            name: "Dress", archive: "Dress.zip", installed_at: 1, library: "L", existing: 1, thumbnail: None,
            folders: vec![f("People\\G9\\Clothing"), f("People\\G9\\Clothing\\Dress"), f("People\\G9\\Clothing\\Dress\\Already there")],
            files: &[f("People\\G9\\Clothing\\Dress.png"), f("People\\G9\\Clothing\\Dress\\Dress.duf")], existing_files: &[],
        }).unwrap();
        assert_eq!(list_products(&c).unwrap()[0].folders, ["People\\G9\\Clothing\\Dress", "People\\G9\\Clothing\\Dress\\Already there"]);
    }

    #[test]
    fn export_then_import_adds_only_missing_products() {
        let dir = tempfile::tempdir().unwrap();
        let product = |name: &'static str, files: &'static [String]| NewProduct {
            name, archive: "a.zip", installed_at: 1, library: "L", folders: vec![], existing: 2, thumbnail: Some(b"jpg"), files, existing_files: files,
        };
        let files: &'static [String] = Vec::leak(vec!["People\\a.duf".to_string()]);
        let mut a = open(&dir.path().join("a.db")).unwrap();
        add_product(&mut a, &product("One", files)).unwrap();
        add_product(&mut a, &product("Two", files)).unwrap();
        let backup = dir.path().join("backup.db");
        export(&a, &backup).unwrap();

        let mut b = open(&dir.path().join("b.db")).unwrap();
        add_product(&mut b, &product("One", files)).unwrap();
        assert_eq!(import(&mut b, &backup, |l| l != "L"), Ok((0, 1)));
        assert_eq!(import(&mut b, &backup, |l| l == "L"), Ok((1, 0)));
        assert_eq!(import(&mut b, &backup, |_| true), Ok((0, 0)));
        let two = list_products(&b).unwrap().into_iter().find(|p| p.name == "Two").unwrap();
        assert_eq!(product_files(&b, two.id).unwrap(), ("L".to_string(), files.to_vec()));
    }

    #[test]
    fn uninstall_keeps_files_other_products_need() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        std::fs::create_dir(&lib).unwrap();
        let library = lib.display().to_string();
        let mut c = open(Path::new(":memory:")).unwrap();
        let s = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let add = |c: &mut Connection, name: &str, files: &[&str], existing: &[&str]| {
            for f in files {
                std::fs::write(lib.join(f), "x").unwrap();
            }
            add_product(c, &NewProduct {
                name, archive: name, installed_at: 1, library: &library, folders: vec![], existing: existing.len(), thumbnail: None,
                files: &s(files), existing_files: &s(existing),
            }).unwrap();
        };
        let remove = |c: &mut Connection, name: &str| {
            let id = c.query_row("SELECT id FROM products WHERE name = ?1", [name], |r| r.get(0)).unwrap();
            uninstall(c, id, |paths| { paths.iter().for_each(|p| std::fs::remove_file(p).unwrap()); Ok(()) })
        };
        let there = |f: &str| dir.path().join("lib").join(f).exists();

        add(&mut c, "A", &["a.duf", "shared.dsf"], &[]);
        add(&mut c, "B", &["b.duf"], &["Shared.dsf"]);
        // Installed again: no second entry.
        add(&mut c, "B", &[], &["b.duf", "Shared.dsf"]);
        assert_eq!(list_products(&c).unwrap().len(), 2);

        assert_eq!(remove(&mut c, "A"), Ok(1));
        assert!(!there("a.duf") && there("shared.dsf"));

        // An unplugged drive: nothing is forgotten.
        let away = dir.path().join("away");
        std::fs::rename(dir.path().join("lib"), &away).unwrap();
        assert!(remove(&mut c, "B").unwrap_err().contains("isn't available"));
        assert_eq!(list_products(&c).unwrap().len(), 1);
        std::fs::rename(&away, dir.path().join("lib")).unwrap();

        // B took the shared file over, and is the last one to need it.
        assert_eq!(remove(&mut c, "B"), Ok(2));
        assert!(!there("shared.dsf") && list_products(&c).unwrap().is_empty());
    }

    #[test]
    fn import_refuses_other_files_and_paths_outside_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = open(&dir.path().join("a.db")).unwrap();
        let text = dir.path().join("text.db");
        std::fs::write(&text, "not a database").unwrap();
        assert!(import(&mut c, &text, |_| true).is_err());
        for bad in ["..\\..\\x.txt", "C:\\x.txt"] {
            let path = dir.path().join("bad.db");
            let _ = std::fs::remove_file(&path);
            let mut b = open(&path).unwrap();
            add_product(&mut b, &NewProduct {
                name: "Bad", archive: "b.zip", installed_at: 1, library: "L", folders: vec![], existing: 0, thumbnail: None, files: &[bad.to_string()], existing_files: &[],
            }).unwrap();
            drop(b);
            assert!(import(&mut c, &path, |_| true).is_err());
        }
        assert!(list_products(&c).unwrap().is_empty());
    }

    #[test]
    fn ownership_transfer_avoids_duplicates_and_updates_existing_count() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().display().to_string();
        std::fs::write(dir.path().join("shared.dsf"), "x").unwrap();
        let shared = ["shared.dsf".to_string()];
        let mut c = open(Path::new(":memory:")).unwrap();
        let add = |c: &mut Connection, name, files, existing_files: &[String]| {
            add_product(c, &NewProduct {
                name, archive: name, installed_at: 1, library: &lib, folders: vec![],
                existing: existing_files.len(), thumbnail: None, files, existing_files,
            }).unwrap()
        };
        // Two co-owners (e.g. from an imported list) and one user.
        let a1 = add(&mut c, "A1", &shared, &[]);
        let a2 = add(&mut c, "A2", &shared, &[]);
        let b = add(&mut c, "B", &[], &shared);

        // Removing A1 keeps A2 as owner; B should not get a duplicate yet.
        assert_eq!(uninstall(&mut c, a1, |_| panic!("A2 still owns it")), Ok(0));
        let b_row = list_products(&c).unwrap().into_iter().find(|p| p.id == b).unwrap();
        assert_eq!((b_row.file_count, b_row.existing_count), (0, 1));

        // Removing A2 transfers ownership once to B and moves it out of product_existing.
        assert_eq!(uninstall(&mut c, a2, |_| panic!("B still needs it")), Ok(0));
        let b_row = list_products(&c).unwrap().into_iter().find(|p| p.id == b).unwrap();
        assert_eq!((b_row.file_count, b_row.existing_count), (1, 0));

        // Removing B deletes the file once.
        assert_eq!(uninstall(&mut c, b, |p| { assert_eq!(p, [dir.path().join("shared.dsf")]); Ok(()) }), Ok(1));
    }
}
