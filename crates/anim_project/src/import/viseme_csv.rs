//! Plain viseme CSV importer (spec §41,
//! `crates/anim_project/src/import/viseme_csv.rs`).
//!
//! The CSV format is the same shape as the AnimVis table but is authored by
//! hand in a spreadsheet, so the importer is strict about ordering and
//! duration.

use crate::import::animvis::viseme_by_name;
use crate::import::ImportError;
use crate::schema::dialogue::{CueSource, StableId, VisemeCue};
use anim_core::FramePos;

/// Import viseme cues from a plain CSV payload.
///
/// Format: `viseme,start_frame,end_frame[,strength]`
/// Lines starting with `#` are comments; a leading header row is skipped.
pub fn visemes_from_csv(bytes: &[u8]) -> Result<Vec<VisemeCue>, ImportError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::NotUtf8)?;
    let mut cues: Vec<VisemeCue> = Vec::new();
    let mut previous_start: Option<u64> = None;

    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(',').map(str::trim);
        let name = fields.next().ok_or_else(|| ImportError::MalformedLine {
            line: i,
            detail: "missing viseme".into(),
        })?;
        let start_raw = fields.next().ok_or_else(|| ImportError::MalformedLine {
            line: i,
            detail: "missing start frame".into(),
        })?;
        let Ok(start) = start_raw.parse::<u64>() else {
            // A header row is detected by a non-numeric start frame AND a
            // name that is not a known viseme.
            if cues.is_empty() && viseme_by_name(name).is_none() {
                // header row — skip it
                continue;
            }
            return Err(ImportError::MalformedLine {
                line: i,
                detail: format!("invalid start frame {start_raw}"),
            });
        };
        let end_raw = fields.next().ok_or_else(|| ImportError::MalformedLine {
            line: i,
            detail: "missing end frame".into(),
        })?;
        let end = end_raw.parse::<u64>().map_err(|_| ImportError::MalformedLine {
            line: i,
            detail: format!("invalid end frame {end_raw}"),
        })?;
        if end <= start {
            return Err(ImportError::ZeroDuration { line: i });
        }
        if let Some(prev) = previous_start {
            if start < prev {
                return Err(ImportError::TimecodeOrder { line: i });
            }
        }
        previous_start = Some(start);
        let viseme = viseme_by_name(name).ok_or_else(|| ImportError::MalformedLine {
            line: i,
            detail: format!("unknown viseme {name}"),
        })?;
        let strength = fields.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.0);
        cues.push(VisemeCue {
            id: StableId::from_u64(cues.len() as u64),
            viseme,
            start: FramePos::from_f64(start as f64),
            end: FramePos::from_f64(end as f64),
            strength,
            source: CueSource::Table,
        });
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_import_is_deterministic() {
        let payload = b"AH,0,6\nEE,6,12\n";
        let a = visemes_from_csv(payload).unwrap();
        let b = visemes_from_csv(payload).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 2);
        assert_eq!(a[1].start, FramePos::from_f64(6.0));
    }

    #[test]
    fn csv_rejects_bad_timing() {
        assert!(visemes_from_csv(b"AH,6,6\n").is_err());
        assert!(visemes_from_csv(b"AH,10,12\nEE,2,4\n").is_err());
        assert!(visemes_from_csv(b"NOPE,0,6\n").is_err());
    }
}
