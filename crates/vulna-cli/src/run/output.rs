//! Where `--report` writes, and in which format.

use std::{
    fmt,
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
    str::FromStr,
};

use anyhow::Context as _;
use vulna_api::{AppState, SessionReport, report};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Json,
    Markdown,
    Junit,
    /// The request log, as `GET /api/har` serves it.
    Har,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Json => "JSON",
            Self::Markdown => "Markdown",
            Self::Junit => "JUnit",
            Self::Har => "HAR",
        })
    }
}

/// A `--report` file: `PATH` with a known extension, or `FORMAT:PATH`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReportTarget {
    pub(crate) format: Format,
    pub(crate) path: PathBuf,
}

const PREFIXES: [(&str, Format); 6] = [
    ("json", Format::Json),
    ("md", Format::Markdown),
    ("markdown", Format::Markdown),
    ("junit", Format::Junit),
    ("xml", Format::Junit),
    ("har", Format::Har),
];

impl FromStr for ReportTarget {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Some((prefix, path)) = s.split_once(':')
            && let Some(&(_, format)) = PREFIXES.iter().find(|(p, _)| *p == prefix)
        {
            if path.is_empty() {
                return Err(format!("`{s}` names no file after `{prefix}:`"));
            }
            return Ok(Self {
                format,
                path: path.into(),
            });
        }
        let path = PathBuf::from(s);
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let format = match extension.as_deref() {
            Some("json") => Format::Json,
            Some("md" | "markdown") => Format::Markdown,
            Some("xml") => Format::Junit,
            Some("har") => Format::Har,
            _ => {
                return Err(format!(
                    "can't tell the format of `{s}`: end it in .json, .md, .xml or .har, \
                     or put json:, md:, junit: or har: in front"
                ));
            }
        };
        Ok(Self { format, path })
    }
}

/// Writes `report` (or, for HAR, the request log) to `target`, making its
/// folder if it doesn't exist.
pub(crate) fn write(
    target: &ReportTarget,
    report: &SessionReport,
    state: &AppState,
) -> anyhow::Result<()> {
    let path = &target.path;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let written = match target.format {
        Format::Json => serde_json::to_vec_pretty(report)
            .map_err(anyhow::Error::from)
            .and_then(|mut json| {
                json.push(b'\n');
                write_file(path, &json)
            }),
        Format::Markdown => write_file(path, report::markdown(report).as_bytes()),
        Format::Junit => write_file(path, report::junit(report).as_bytes()),
        Format::Har => File::create(path)
            .map_err(anyhow::Error::from)
            .and_then(|file| {
                let mut out = BufWriter::new(file);
                state.write_har(&mut out)?;
                out.flush()?;
                Ok(())
            }),
    };
    written.with_context(|| {
        format!(
            "failed to write the {} report to {}",
            target.format,
            path.display()
        )
    })
}

fn write_file(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(s: &str) -> Result<(Format, PathBuf), String> {
        s.parse::<ReportTarget>().map(|t| (t.format, t.path))
    }

    #[test]
    fn picks_the_format_by_extension_or_prefix() {
        assert_eq!(
            target("out/r.json"),
            Ok((Format::Json, "out/r.json".into()))
        );
        assert_eq!(target("r.MD"), Ok((Format::Markdown, "r.MD".into())));
        assert_eq!(
            target("r.markdown"),
            Ok((Format::Markdown, "r.markdown".into()))
        );
        assert_eq!(target("junit.xml"), Ok((Format::Junit, "junit.xml".into())));
        assert_eq!(target("run.har"), Ok((Format::Har, "run.har".into())));
        assert_eq!(
            target("md:/tmp/summary"),
            Ok((Format::Markdown, "/tmp/summary".into()))
        );
        assert_eq!(target("junit:out"), Ok((Format::Junit, "out".into())));
        assert_eq!(target("json:a:b"), Ok((Format::Json, "a:b".into())));
        assert!(target("report").is_err());
        assert!(target("report.txt").is_err());
        assert!(target("md:").is_err());
        assert!(target("C:report").is_err(), "not a format prefix");
    }
}
