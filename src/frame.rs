//! Boiler frame format.
//!
//! The boiler sends one line per second on its telnet port: the `pm` marker
//! followed by space-separated values. The meaning of each position is
//! described in `neo-hv.json`, where index 0 is the first value after `pm`.

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const FIELDS_JSON: &str = include_str!("../neo-hv.json");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Field {
    pub index: usize,
    pub slug: String,
}

/// Resolves the configured slugs to frame fields.
pub fn select_fields(slugs: &[String]) -> Result<Vec<Field>> {
    let known: Vec<Field> =
        serde_json::from_str(FIELDS_JSON).context("invalid embedded neo-hv.json")?;
    if slugs.is_empty() {
        bail!("no entries to publish");
    }
    slugs
        .iter()
        .map(|slug| {
            known
                .iter()
                .find(|field| field.slug == *slug)
                .cloned()
                .with_context(|| format!("unknown entry \"{slug}\" (see neo-hv.json)"))
        })
        .collect()
}

/// Splits a line into its values, or returns `None` if it is not a `pm` frame.
pub fn parse(line: &str) -> Option<Vec<&str>> {
    let mut tokens = line.split_ascii_whitespace();
    (tokens.next()? == "pm").then(|| tokens.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured from a Neo-HV 20.
    const FRAME: &str = "pm 1 2.7 0 43.8 80 42.5 69 31.4 0 0 0 45.9 33.1 32.1 11 0 31.0 0 3 0 0 0 0 0.00 0.00 5 54.6 30 -20.0 -20.0 2.7 3.6 0 58 50.0 100.0 121.0 68 63 63 3 0 0 -20.0 0 20.0 20.0 0 1 37.0 37 15.9 18.1 1 1 120.0 0 20.0 20.0 0 1 -20.0 0 20.0 20.0 0 1 -20.0 0 46.1 58 1 1 -20.0 0 0.0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0.00 406 A0 8 0 0 0 0 0 \r\n";

    fn value(slug: &str) -> &'static str {
        let fields = select_fields(&[slug.to_owned()]).unwrap();
        parse(FRAME).unwrap()[fields[0].index]
    }

    #[test]
    fn extracts_values_from_a_real_frame() {
        assert_eq!(parse(FRAME).unwrap().len(), 101);
        assert_eq!(value("boiler_state"), "1");
        assert_eq!(value("boiler_temp"), "43.8");
        assert_eq!(value("buffer_charge"), "31.0");
        assert_eq!(value("outdoor_temp"), "2.7");
        assert_eq!(value("dhw1_temp"), "46.1");
    }

    #[test]
    fn every_known_field_fits_in_the_frame() {
        let known: Vec<Field> = serde_json::from_str(FIELDS_JSON).unwrap();
        assert!(known.iter().all(|field| field.index < 101));
    }

    #[test]
    fn ignores_other_lines() {
        assert_eq!(parse("\r\n"), None);
        assert_eq!(parse("z 10:21:00 something"), None);
        // Tail of a frame, as may be received right after connecting.
        assert_eq!(parse("0 0.00 406 A0 8 0\r\n"), None);
    }

    #[test]
    fn rejects_unknown_entries() {
        assert!(select_fields(&["nope".to_owned()]).is_err());
        assert!(select_fields(&[]).is_err());
    }
}
