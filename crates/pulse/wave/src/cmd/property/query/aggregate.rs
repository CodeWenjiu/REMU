use super::{Expr, WaveError};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) enum Reduction {
    Count,
    Sum,
    Min,
    Max,
    Mean,
    Percentile(usize),
    Histogram(u64),
}

impl Reduction {
    pub(super) fn parse(ast: &Expr) -> Result<(Option<Self>, &Expr), WaveError> {
        let Expr::Call(name, args) = ast else {
            return Ok((None, ast));
        };
        let op = match name.as_str() {
            "count" => Self::Count,
            "sum" => Self::Sum,
            "min" => Self::Min,
            "max" => Self::Max,
            "mean" => Self::Mean,
            "percentile" => match args.as_slice() {
                [input, Expr::Const(p)] if *p <= 100 => {
                    return Ok((Some(Self::Percentile(*p as usize)), input));
                }
                _ => {
                    return Err(WaveError::Parse(
                        "expected percentile(series, 0..100)".into(),
                    ));
                }
            },
            "histogram" => match args.as_slice() {
                [_] => Self::Histogram(1),
                [input, Expr::Const(width)] if *width > 0 => {
                    return Ok((Some(Self::Histogram(*width)), input));
                }
                _ => {
                    return Err(WaveError::Parse(
                        "expected histogram(series[, positive_width])".into(),
                    ));
                }
            },
            _ => return Ok((None, ast)),
        };
        let [input] = args.as_slice() else {
            return Err(WaveError::Parse(format!("{name} expects one argument")));
        };
        Ok((Some(op), input))
    }
}

#[derive(Default)]
pub(super) struct Accumulator {
    pub count: usize,
    sum: u128,
    extreme: Option<u64>,
    values: Vec<u64>,
    bins: BTreeMap<u64, usize>,
}
impl Accumulator {
    pub(super) fn push(
        &mut self,
        op: &Reduction,
        value: Option<u64>,
        cycle: u64,
    ) -> Result<(), WaveError> {
        self.count += 1;
        if matches!(op, Reduction::Count) {
            return Ok(());
        }
        let v = value.ok_or_else(|| {
            WaveError::Parse(format!(
                "unknown sample at cycle {cycle} in numeric reduction"
            ))
        })?;
        match op {
            Reduction::Count => unreachable!(),
            Reduction::Sum | Reduction::Mean => self.sum += v as u128,
            Reduction::Min => self.extreme = Some(self.extreme.unwrap_or(v).min(v)),
            Reduction::Max => self.extreme = Some(self.extreme.unwrap_or(v).max(v)),
            Reduction::Histogram(w) => *self.bins.entry(v / w * w).or_default() += 1,
            Reduction::Percentile(_) => self.values.push(v),
        }
        Ok(())
    }
    pub(super) fn finish(mut self, op: &Reduction) -> Result<Value, WaveError> {
        Ok(match op {
            Reduction::Count => json!(self.count),
            Reduction::Sum => json!(
                u64::try_from(self.sum).map_err(|_| WaveError::Parse("sum exceeds u64".into()))?
            ),
            Reduction::Min | Reduction::Max => json!(self.extreme),
            Reduction::Mean if self.count > 0 => json!(self.sum as f64 / self.count as f64),
            Reduction::Percentile(p) if self.count > 0 => {
                let rank = (p * self.count).div_ceil(100).saturating_sub(1);
                json!(*self.values.select_nth_unstable(rank).1)
            }
            Reduction::Mean | Reduction::Percentile(_) => Value::Null,
            Reduction::Histogram(_) => json!(self.bins),
        })
    }
}
