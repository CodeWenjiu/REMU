use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args as ClapArgs, Subcommand};

use crate::model::{SCHEMA, Scorecard};
use crate::svg::Svg;

const WIDTH: f64 = 880.0;
const HEIGHT: f64 = 480.0;
const LEFT: f64 = 120.0;
const RIGHT: f64 = 40.0;
const TOP: f64 = 60.0;
const BOTTOM: f64 = 110.0;

const COLORS: [&str; 5] = ["#2563eb", "#16a34a", "#ea580c", "#9333ea", "#0891b2"];

#[derive(ClapArgs)]
pub(crate) struct Args {
    #[command(subcommand)]
    kind: Kind,
}

#[derive(Subcommand)]
enum Kind {
    /// One bar per object: mean cycles per step, with the min..max range.
    Compare {
        #[arg(long)]
        out: PathBuf,
        #[arg(required = true)]
        cards: Vec<PathBuf>,
    },
    /// Each object's 32-bucket step distribution.
    Histogram {
        #[arg(long)]
        out: PathBuf,
        #[arg(required = true)]
        cards: Vec<PathBuf>,
    },
}

pub(crate) fn run(args: &Args) -> Result<()> {
    let (out, cards) = match &args.kind {
        Kind::Compare { out, cards } | Kind::Histogram { out, cards } => (out, cards),
    };
    let loaded = cards
        .iter()
        .map(|path| load(path))
        .collect::<Result<Vec<_>>>()?;
    let svg = match &args.kind {
        Kind::Compare { .. } => compare(&loaded),
        Kind::Histogram { .. } => histogram(&loaded),
    };
    std::fs::write(out, svg).with_context(|| format!("write {}", out.display()))?;
    Ok(())
}

fn load(path: &Path) -> Result<Scorecard> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let card: Scorecard =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    if card.schema != SCHEMA {
        bail!(
            "{}: expected schema {SCHEMA}, got `{}`",
            path.display(),
            card.schema
        );
    }
    Ok(card)
}

fn compare(cards: &[Scorecard]) -> String {
    let mut svg = Svg::new(WIDTH, HEIGHT);
    let plot_width = WIDTH - LEFT - RIGHT;
    let plot_height = HEIGHT - TOP - BOTTOM;
    let values: Vec<f64> = cards
        .iter()
        .map(|card| card.measurement.cycles_per_step.mean.unwrap_or(0.0))
        .collect();
    let y_max = values.iter().cloned().fold(0.0, f64::max).max(1.0) * 1.15;

    for tick in 0..=4 {
        let value = y_max * tick as f64 / 4.0;
        let y = TOP + plot_height - (value / y_max) * plot_height;
        svg.line(LEFT, y, WIDTH - RIGHT, y, "#e5e7eb", 1.0);
        svg.text(LEFT - 10.0, y + 4.0, 12.0, "end", &format!("{value:.0}"));
    }
    svg.text(LEFT - 10.0, TOP - 18.0, 13.0, "start", "cycles / step");
    svg.text(WIDTH / 2.0, 30.0, 16.0, "middle", "Subject comparison");

    let slot = plot_width / cards.len() as f64;
    let bar_width = (slot * 0.5).min(120.0);
    for (index, card) in cards.iter().enumerate() {
        let center = LEFT + slot * (index as f64 + 0.5);
        let mean = card.measurement.cycles_per_step.mean.unwrap_or(0.0);
        let bar_height = (mean / y_max) * plot_height;
        svg.rect(
            center - bar_width / 2.0,
            TOP + plot_height - bar_height,
            bar_width,
            bar_height,
            color(index),
        );

        if let (Some(min), Some(max)) = (
            card.measurement.cycles_per_step.min,
            card.measurement.cycles_per_step.max,
        ) {
            let y_min = TOP + plot_height - (min as f64 / y_max) * plot_height;
            let y_max_px = TOP + plot_height - (max as f64 / y_max) * plot_height;
            svg.line(center, y_min, center, y_max_px, "#111111", 1.5);
            svg.line(center - 8.0, y_min, center + 8.0, y_min, "#111111", 1.5);
            svg.line(
                center - 8.0,
                y_max_px,
                center + 8.0,
                y_max_px,
                "#111111",
                1.5,
            );
        }

        svg.text(
            center,
            TOP + plot_height + 22.0,
            13.0,
            "middle",
            &card.object.name,
        );
        let ms = mean / card.platform.clock_hz as f64 * 1000.0;
        svg.text(
            center,
            TOP + plot_height + 40.0,
            11.0,
            "middle",
            &format!("{ms:.1} ms"),
        );
    }
    svg.finish()
}

fn histogram(cards: &[Scorecard]) -> String {
    let mut svg = Svg::new(WIDTH, HEIGHT);
    let plot_width = WIDTH - LEFT - RIGHT;
    let plot_height = HEIGHT - TOP - BOTTOM;
    let buckets = cards
        .iter()
        .map(|card| card.measurement.histogram.len())
        .max()
        .unwrap_or(0)
        .max(1);
    let y_max = cards
        .iter()
        .flat_map(|card| card.measurement.histogram.iter())
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f64;

    for tick in 0..=4 {
        let value = y_max * tick as f64 / 4.0;
        let y = TOP + plot_height - (value / y_max) * plot_height;
        svg.line(LEFT, y, WIDTH - RIGHT, y, "#e5e7eb", 1.0);
        svg.text(LEFT - 10.0, y + 4.0, 12.0, "end", &format!("{value:.0}"));
    }
    svg.text(LEFT - 10.0, TOP - 18.0, 13.0, "start", "steps");
    svg.text(
        WIDTH / 2.0,
        30.0,
        16.0,
        "middle",
        "Step distribution (log2 buckets)",
    );

    for index in (0..=buckets).step_by(4) {
        let x = LEFT + (index as f64 / buckets as f64) * plot_width;
        svg.line(
            x,
            TOP + plot_height,
            x,
            TOP + plot_height + 6.0,
            "#111111",
            1.0,
        );
        svg.text(
            x,
            TOP + plot_height + 22.0,
            11.0,
            "middle",
            &format!("2^{index}"),
        );
    }

    for (index, card) in cards.iter().enumerate() {
        let points: Vec<(f64, f64)> = card
            .measurement
            .histogram
            .iter()
            .enumerate()
            .map(|(bucket, &count)| {
                let x = LEFT + ((bucket as f64 + 0.5) / buckets as f64) * plot_width;
                let y = TOP + plot_height - (count as f64 / y_max) * plot_height;
                (x, y)
            })
            .collect();
        svg.polyline(&points, color(index), 2.0);
        for (x, y) in &points {
            svg.circle(*x, *y, 2.5, color(index));
        }

        let lx = WIDTH - RIGHT - 150.0;
        let ly = TOP + 16.0 + index as f64 * 18.0;
        svg.rect(lx, ly - 9.0, 10.0, 10.0, color(index));
        svg.text(lx + 16.0, ly, 12.0, "start", &card.object.name);
    }
    svg.finish()
}

fn color(index: usize) -> &'static str {
    COLORS[index % COLORS.len()]
}
