//! AnimVis-style table importer (spec §41,
//! `crates/anim_project/src/import/animvis.rs`).
//!
//! The importer is deterministic and human-editable. It never reads files
//! during evaluation — the caller supplies the bytes and the resulting cue
//! list becomes saved project data.

use crate::import::ImportError;
use crate::schema::dialogue::{CueSource, StableId, VisemeCue, VisemeId};
use anim_core::FramePos;

/// The canonical versioned viseme set (spec §41 Viseme mapping).
///
/// Sil, Ah, Ee, Ih, Oh, Oo, W, F, L, R, Mm, N, K.
pub const VISEME_SET: [(VisemeId, &str); 13] = [
    (VisemeId::from_u8(0), "SIL"),
    (VisemeId::from_u8(1), "AH"),
    (VisemeId::from_u8(2), "EE"),
    (VisemeId::from_u8(3), "IH"),
    (VisemeId::from_u8(4), "OH"),
    (VisemeId::from_u8(5), "OO"),
    (VisemeId::from_u8(6), "W"),
    (VisemeId::from_u8(7), "F"),
    (VisemeId::from_u8(8), "L"),
    (VisemeId::from_u8(9), "R"),
    (VisemeId::from_u8(10), "MM"),
    (VisemeId::from_u8(11), "N"),
    (VisemeId::from_u8(12), "K"),
];

// The viseme set's version used to be a `VISEME_SET_VERSION` constant
// re-exported by `import/mod.rs` and read by nothing, not even by the importer
// that emits the record. A number no reader consults cannot make "bumping this
// is a schema migration" true, so it is gone (WP22 Tier 3, ADR-0023); the
// VISEMES table above is the contract, and `tests/version_discipline.rs` stops a
// reader-less version field from coming back.

/// Look up a viseme by its canonical name (case-insensitive).
pub fn viseme_by_name(name: &str) -> Option<VisemeId> {
    let upper = name.trim().to_ascii_uppercase();
    VISEME_SET.iter().find(|(_, n)| *n == upper).map(|(v, _)| *v)
}

/// The canonical name of a viseme.
pub fn viseme_name(viseme: VisemeId) -> Option<&'static str> {
    VISEME_SET.iter().find(|(v, _)| *v == viseme).map(|(_, n)| *n)
}

/// Build a viseme cue list from explicit (viseme, start-frame, end-frame)
/// triples.
///
/// The result is ordered by start time and every cue gets a stable id derived
/// from its position, so identical inputs always produce identical bytes.
pub fn cues_from_table(
    entries: &[(VisemeId, u64, u64)],
    source: CueSource,
) -> Result<Vec<VisemeCue>, ImportError> {
    let mut cues = Vec::with_capacity(entries.len());
    for (i, (viseme, start, end)) in entries.iter().enumerate() {
        if end <= start {
            return Err(ImportError::ZeroDuration { line: i });
        }
        cues.push(VisemeCue {
            id: StableId::from_u64(i as u64),
            viseme: *viseme,
            start: FramePos::from_f64(*start as f64),
            end: FramePos::from_f64(*end as f64),
            strength: 1.0,
            source,
        });
    }
    Ok(cues)
}

/// Import viseme cues from an AnimVis-style table payload.
///
/// The format is a comma-separated table:
/// `viseme,start_frame,end_frame[,strength]`
///
/// Lines starting with `#` are comments; a trailing header row is ignored.
pub fn import_animvis(bytes: &[u8]) -> Result<Vec<VisemeCue>, ImportError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::NotUtf8)?;
    let mut entries: Vec<(VisemeId, u64, u64, f64)> = Vec::new();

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
        // A header row is detected by a non-numeric start frame.
        let start_raw = fields.next().ok_or_else(|| ImportError::MalformedLine {
            line: i,
            detail: "missing start frame".into(),
        })?;
        let Ok(start) = start_raw.parse::<u64>() else {
            // A header row is detected by a non-numeric start frame AND a
            // name that is not a known viseme.
            if entries.is_empty() && viseme_by_name(name).is_none() {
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
        let strength = fields.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.0);
        let viseme = viseme_by_name(name).ok_or_else(|| ImportError::MalformedLine {
            line: i,
            detail: format!("unknown viseme {name}"),
        })?;
        entries.push((viseme, start, end, strength));
    }

    let mut cues = Vec::with_capacity(entries.len());
    let mut previous_start: Option<u64> = None;
    for (i, (viseme, start, end, strength)) in entries.iter().enumerate() {
        if end <= start {
            return Err(ImportError::ZeroDuration { line: i });
        }
        // Bad viseme timing or timecode ordering rejects import BEFORE any
        // mutation (spec §41 Error handling).
        if let Some(prev) = previous_start {
            if *start < prev {
                return Err(ImportError::TimecodeOrder { line: i });
            }
        }
        previous_start = Some(*start);
        cues.push(VisemeCue {
            id: StableId::from_u64(i as u64),
            viseme: *viseme,
            start: FramePos::from_f64(*start as f64),
            end: FramePos::from_f64(*end as f64),
            strength: *strength,
            source: CueSource::Table,
        });
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viseme_set_is_canonical() {
        assert_eq!(VISEME_SET.len(), 13);
        assert_eq!(viseme_by_name("AH"), Some(VisemeId::from_u8(1)));
        assert_eq!(viseme_by_name("ah"), Some(VisemeId::from_u8(1)));
        assert_eq!(viseme_by_name("MM"), Some(VisemeId::from_u8(10)));
        assert_eq!(viseme_by_name("ZZ"), None);
        assert_eq!(viseme_name(VisemeId::from_u8(12)), Some("K"));
    }

    #[test]
    fn import_is_deterministic() {
        let payload = b"# comment\nAH,0,6\nEE,6,12\n";
        let a = import_animvis(payload).unwrap();
        let b = import_animvis(payload).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].viseme, VisemeId::from_u8(1));
        assert_eq!(a[0].start, FramePos::from_f64(0.0));
        assert_eq!(a[0].end, FramePos::from_f64(6.0));
        assert_eq!(a[0].source, CueSource::Table);
    }

    #[test]
    fn header_row_is_skipped() {
        let cues = import_animvis(b"viseme,start,end\nAH,0,6\n").unwrap();
        assert_eq!(cues.len(), 1);
    }

    #[test]
    fn malformed_input_is_rejected() {
        assert!(import_animvis(b"ZZ,0,6\n").is_err());
        assert!(import_animvis(b"AH,0\n").is_err());
        assert!(import_animvis(b"AH,x,6\n").is_err());
        assert!(import_animvis(&[0xff, 0xfe]).is_err());
    }

    #[test]
    fn zero_duration_cue_is_rejected() {
        assert!(import_animvis(b"AH,6,6\n").is_err());
    }

    #[test]
    fn out_of_order_cues_are_rejected() {
        assert!(import_animvis(b"AH,10,12\nEE,2,4\n").is_err());
    }

    #[test]
    fn table_builder_rejects_zero_duration() {
        let entries = [(VisemeId::from_u8(1), 4_u64, 4_u64)];
        assert!(cues_from_table(&entries, CueSource::Manual).is_err());
    }
}
