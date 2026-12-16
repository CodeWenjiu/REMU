use serde::Serialize;
use tabled::builder::Builder;

use crate::SerdeRange;
use crate::cycle::CycleTick;

/// One `--sample` row: the match's cycle/tick plus the requested values,
/// serialized flat (`{"cycle":5,"tick":5531,"pc":"0x10",...}`) so each row is
/// directly usable as a log entry.
#[derive(Debug, Clone)]
pub(super) struct SampleOut {
    pub(super) cycle: u64,
    pub(super) tick: u64,
    /// `(name, rendered value)` pairs, in `--sample` request order.
    pub(super) values: Vec<(String, String)>,
}

impl Serialize for SampleOut {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut out = s.serialize_map(Some(2 + self.values.len()))?;
        out.serialize_entry("cycle", &self.cycle)?;
        out.serialize_entry("tick", &self.tick)?;
        for (name, v) in &self.values {
            out.serialize_entry(name.as_str(), v)?;
        }
        out.end()
    }
}

/// A `property` query's output, shaped by `--count`, the number of `--eval`
/// columns and `--sample`. `untagged` forwards serialization to the inner
/// value, so the JSON shape matches the single-variant outputs exactly.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum PropertyOutput {
    Ranges(PropertyOut),
    Count(PropertyCountOut),
    Columns(PropertyColumnsOut),
    Counts(PropertyCountsOut),
    Samples(PropertySamplesOut),
}

impl std::fmt::Display for PropertyOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PropertyOutput::Ranges(o) => write!(f, "{o}"),
            PropertyOutput::Count(o) => write!(f, "{o}"),
            PropertyOutput::Columns(o) => write!(f, "{o}"),
            PropertyOutput::Counts(o) => write!(f, "{o}"),
            PropertyOutput::Samples(o) => write!(f, "{o}"),
        }
    }
}

pub(super) fn counts(
    columns: Vec<(String, usize)>,
    cycles: SerdeRange<usize>,
    total_cycles: usize,
) -> PropertyOutput {
    match columns.len() {
        1 => PropertyOutput::Count(PropertyCountOut {
            cycles,
            total_cycles,
            count: columns[0].1,
        }),
        _ => PropertyOutput::Counts(PropertyCountsOut {
            cycles,
            total_cycles,
            columns: columns
                .iter()
                .map(|(name, m)| CountOut {
                    name: name.clone(),
                    count: *m,
                })
                .collect(),
        }),
    }
}

pub(super) fn render(
    columns: &[(String, Vec<SerdeRange<CycleTick>>)],
    cycles: SerdeRange<usize>,
    total_cycles: usize,
    max: Option<usize>,
    samples: &[(SerdeRange<CycleTick>, SampleOut)],
) -> PropertyOutput {
    // `--sample` implies a single --eval column (enforced by the caller);
    // its rows carry both the match and the sampled values.
    if !samples.is_empty() {
        return PropertyOutput::Samples(PropertySamplesOut {
            cycles,
            total_cycles,
            max,
            matches: samples.iter().map(|(m, _)| m.clone()).collect(),
            samples: samples.iter().map(|(_, s)| s).cloned().collect(),
        });
    }
    match columns.len() {
        1 => PropertyOutput::Ranges(PropertyOut {
            cycles,
            total_cycles,
            max,
            matches: columns[0].1.clone(),
        }),
        _ => PropertyOutput::Columns(PropertyColumnsOut {
            cycles,
            total_cycles,
            max,
            columns: columns
                .iter()
                .map(|(name, m)| ColumnOut {
                    name: name.clone(),
                    matches: m.clone(),
                })
                .collect(),
        }),
    }
}

#[derive(Serialize)]
pub(super) struct PropertyOut {
    #[serde(flatten)]
    pub(super) cycles: SerdeRange<usize>,
    pub(super) total_cycles: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max: Option<usize>,
    pub(super) matches: Vec<SerdeRange<CycleTick>>,
}

impl std::fmt::Display for PropertyOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for ts in &self.matches {
            writeln!(f, "{ts}")?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(super) struct PropertySamplesOut {
    #[serde(flatten)]
    pub(super) cycles: SerdeRange<usize>,
    pub(super) total_cycles: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max: Option<usize>,
    pub(super) matches: Vec<SerdeRange<CycleTick>>,
    pub(super) samples: Vec<SampleOut>,
}

impl std::fmt::Display for PropertySamplesOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (m, s) in self.matches.iter().zip(&self.samples) {
            write!(f, "{m}")?;
            for (name, v) in &s.values {
                write!(f, "  {name}={v}")?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(super) struct PropertyCountOut {
    #[serde(flatten)]
    pub(super) cycles: SerdeRange<usize>,
    pub(super) total_cycles: usize,
    pub(super) count: usize,
}

impl std::fmt::Display for PropertyCountOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.count)
    }
}

#[derive(Serialize)]
pub(super) struct PropertyColumnsOut {
    #[serde(flatten)]
    pub(super) cycles: SerdeRange<usize>,
    pub(super) total_cycles: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) max: Option<usize>,
    pub(super) columns: Vec<ColumnOut>,
}

#[derive(Serialize)]
pub(super) struct ColumnOut {
    pub(super) name: String,
    pub(super) matches: Vec<SerdeRange<CycleTick>>,
}

impl std::fmt::Display for PropertyColumnsOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Rows are time segments partitioned by every match endpoint; cells
        // mark whether the column's expression fired there.
        let mut builder = Builder::default();
        let mut header: Vec<String> = vec!["time".into()];
        header.extend(self.columns.iter().map(|c| c.name.clone()));
        builder.push_record(header);
        for (ts, cells) in union_segments(&self.columns) {
            let mut row: Vec<String> = vec![ts.to_string()];
            row.extend(
                cells
                    .iter()
                    .map(|&b| if b { "1".into() } else { "0".into() }),
            );
            builder.push_record(row);
        }
        writeln!(f, "{}", builder.build())
    }
}

#[derive(Serialize)]
pub(super) struct PropertyCountsOut {
    #[serde(flatten)]
    pub(super) cycles: SerdeRange<usize>,
    pub(super) total_cycles: usize,
    pub(super) columns: Vec<CountOut>,
}

#[derive(Serialize)]
pub(super) struct CountOut {
    pub(super) name: String,
    pub(super) count: usize,
}

impl std::fmt::Display for PropertyCountsOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut builder = Builder::default();
        builder.push_record(["expr", "count"]);
        for c in &self.columns {
            builder.push_record([c.name.as_str(), &c.count.to_string()]);
        }
        writeln!(f, "{}", builder.build())
    }
}

/// Partition the union of all matches into disjoint `[from, to]` segments,
/// each tagged with which columns cover it. A point match `[p, p]` yields a
/// degenerate segment `[p, p]`; a range covers a segment iff it contains it.
/// Segments are compared in the cycle domain.
fn union_segments(columns: &[ColumnOut]) -> Vec<(SerdeRange<u64>, Vec<bool>)> {
    // Endpoints of every range, plus degenerate single-point segments.
    let mut pts: Vec<u64> = Vec::new();
    let mut points: Vec<u64> = Vec::new();
    for c in columns {
        for r in &c.matches {
            let (a, b) = (r.0.start().cycle, r.0.end().cycle);
            pts.push(a);
            pts.push(b);
            if a == b {
                points.push(a);
            }
        }
    }
    pts.sort_unstable();
    pts.dedup();
    let mut segs: Vec<(u64, u64)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    segs.extend(points.into_iter().map(|p| (p, p)));
    segs.sort_unstable();
    segs.dedup();

    segs.into_iter()
        .map(|(s, e)| {
            let cells: Vec<bool> = columns
                .iter()
                .map(|c| {
                    c.matches
                        .iter()
                        .any(|r| r.0.start().cycle <= s && e <= r.0.end().cycle)
                })
                .collect();
            (SerdeRange(s..=e), cells)
        })
        .collect()
}
