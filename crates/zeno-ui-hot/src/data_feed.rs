//! Spreadsheet feed: drives the live data store from an Excel or CSV file.
//!
//! Column A holds the data key (`match.team1.score`), column B the value. A header row whose
//! second cell reads "value" is skipped. The file is re-read whenever it is saved, so an
//! operator can run a show from a spreadsheet and every bound text updates on air.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use zeno_data::sheet::SpreadsheetReader;
use zeno_data::{DataStore, DataValue};

use crate::app::ZenocastApp;

/// How often the linked file's modification time is checked.
const POLL_EVERY: Duration = Duration::from_millis(750);

/// Result of the last read.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum FeedStatus {
    #[default]
    Idle,
    Synced {
        at: Instant,
        values: usize,
    },
    Error(String),
}

/// Runtime state of the spreadsheet feed (the linked path lives in the project).
#[derive(Debug, Default)]
pub struct FeedState {
    pub status: FeedStatus,
    last_check: Option<Instant>,
    last_mtime: Option<SystemTime>,
    force: bool,
}

impl FeedState {
    /// Re-reads the file on the next poll even if it has not changed.
    pub fn request_sync(&mut self) {
        self.force = true;
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Converts table rows into `(key, value)` pairs.
pub fn rows_to_pairs(rows: &[Vec<DataValue>]) -> Vec<(String, DataValue)> {
    let mut out = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (Some(k), Some(v)) = (row.first(), row.get(1)) else {
            continue;
        };
        let key = k.to_display_string().trim().to_string();
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            continue;
        }
        if i == 0 && v.to_display_string().trim().eq_ignore_ascii_case("value") {
            continue; // header row
        }
        let value = match v {
            DataValue::String(s) => {
                let t = s.trim();
                t.parse::<i64>()
                    .map(DataValue::Integer)
                    .unwrap_or_else(|_| DataValue::String(t.to_string()))
            }
            DataValue::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => {
                DataValue::Integer(*f as i64)
            }
            other => other.clone(),
        };
        out.push((key, value));
    }
    out
}

/// Reads `path` and writes every pair into `store`; returns how many values were applied.
pub fn apply_file(path: &Path, store: &DataStore) -> Result<usize, String> {
    let table = SpreadsheetReader::read_file(path, None).map_err(|e| e.to_string())?;
    let pairs = rows_to_pairs(&table.rows);
    if pairs.is_empty() {
        return Err("No key/value rows found (column A: key, column B: value)".into());
    }
    let n = pairs.len();
    for (k, v) in pairs {
        if store.get(&k).as_ref() != Some(&v) {
            store.set(k, v);
        }
    }
    Ok(n)
}

impl ZenocastApp {
    /// Links a spreadsheet and reads it immediately.
    pub fn link_data_feed(&mut self, path: PathBuf) {
        self.project.data_feed = Some(path.to_string_lossy().to_string());
        self.data_panel_state.feed.reset();
        self.data_panel_state.feed.request_sync();
        self.poll_data_feed();
    }

    /// Stops following the linked spreadsheet (values already applied are kept).
    pub fn unlink_data_feed(&mut self) {
        self.project.data_feed = None;
        self.data_panel_state.feed.reset();
    }

    /// Called every frame; re-reads the linked file when it changes on disk.
    pub fn poll_data_feed(&mut self) {
        let Some(path) = self.project.data_feed.as_ref().map(PathBuf::from) else {
            return;
        };
        let feed = &mut self.data_panel_state.feed;
        let now = Instant::now();
        if !feed.force && feed.last_check.is_some_and(|t| now - t < POLL_EVERY) {
            return;
        }
        feed.last_check = Some(now);
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime.is_none() {
            feed.status = FeedStatus::Error("File not found".into());
            feed.last_mtime = None;
            return;
        }
        if !feed.force && mtime == feed.last_mtime {
            return;
        }
        feed.force = false;
        feed.last_mtime = mtime;
        feed.status = match apply_file(&path, &self.data_store) {
            Ok(values) => FeedStatus::Synced { at: now, values },
            Err(e) => FeedStatus::Error(e),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_skip_header_and_blank_rows() {
        let rows = vec![
            vec![DataValue::from("key"), DataValue::from("value")],
            vec![DataValue::from("match.team1.score"), DataValue::from("3")],
            vec![DataValue::from(""), DataValue::from("x")],
            vec![DataValue::from("bad key"), DataValue::from("x")],
            vec![DataValue::from("match.title"), DataValue::from("Grand Final")],
            vec![DataValue::from("only.key")],
        ];
        let pairs = rows_to_pairs(&rows);
        assert_eq!(
            pairs,
            vec![
                ("match.team1.score".to_string(), DataValue::Integer(3)),
                (
                    "match.title".to_string(),
                    DataValue::String("Grand Final".into())
                ),
            ]
        );
    }

    #[test]
    fn csv_file_updates_store() {
        let dir = std::env::temp_dir().join(format!("zc_feed_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.csv");
        std::fs::write(&path, "key,value\nmatch.team2.score,7\nmatch.team2.name,Falcons\n")
            .unwrap();
        let store = DataStore::new();
        assert_eq!(apply_file(&path, &store), Ok(2));
        assert_eq!(store.get("match.team2.score"), Some(DataValue::Integer(7)));
        assert_eq!(
            store.get("match.team2.name"),
            Some(DataValue::String("Falcons".into()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
