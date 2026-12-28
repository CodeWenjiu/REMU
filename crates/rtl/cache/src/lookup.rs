use nzea::{Circuit, Value, mux_case, mux_tree};

use super::config::{AddrRange, CacheConfig, CacheParameter, log2_ceil};

#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub tag: Value<'a>,
    pub set: Value<'a>,
    pub word: Value<'a>,
}

#[derive(Clone, Copy)]
pub(crate) struct Stage<'a> {
    pub view: View<'a>,
    pub tag: Value<'a>,
    pub cacheable_hit: Value<'a>,
    pub hit: Value<'a>,
    pub miss: Value<'a>,
    pub way: Value<'a>,
    pub word: Value<'a>,
}

pub(crate) fn addr_view<'a>(
    c: &'a Circuit,
    cfg: &CacheConfig,
    addr_width: u32,
    data_width: u32,
    addr: Value<'a>,
) -> View<'a> {
    let index_bits = cfg.index_bits();
    let offset_bits = cfg.offset_bits();
    let byte_bits = log2_ceil(data_width / 8);
    let tag = addr.bits(addr_width - 1, index_bits + offset_bits);
    let set = addr.bits(index_bits + offset_bits - 1, offset_bits);
    let word = if cfg.word_off_bits(data_width) == 0 {
        c.uint(0, 1)
    } else {
        addr.bits(offset_bits - 1, byte_bits)
    };
    View { tag, set, word }
}

pub(crate) fn line_base<'a>(
    c: &'a Circuit,
    cfg: &CacheConfig,
    _addr_width: u32,
    _data_width: u32,
    view: View<'a>,
) -> Value<'a> {
    view.tag.cat(view.set).cat(c.uint(0, cfg.offset_bits()))
}

pub(crate) fn word_aligned<'a>(
    c: &'a Circuit,
    cfg: &CacheConfig,
    _addr_width: u32,
    data_width: u32,
    view: View<'a>,
) -> Value<'a> {
    let mut aligned = view.tag.cat(view.set);
    if cfg.word_off_bits(data_width) > 0 {
        aligned = aligned.cat(view.word);
    }
    let byte_bits = log2_ceil(data_width / 8);
    if byte_bits > 0 {
        aligned = aligned.cat(c.uint(0, byte_bits));
    }
    aligned
}

pub(crate) fn cacheable<'a>(
    c: &'a Circuit,
    addr_width: u32,
    addr: Value<'a>,
    ranges: &[AddrRange],
) -> Value<'a> {
    let mut hit = c.uint(0, 1);
    for range in ranges {
        let base = range.base;
        let end = range.end_exclusive();
        if addr_width < 64 {
            let limit = 1u64 << addr_width;
            if base >= limit {
                continue;
            }
            let above = addr.geq(c.uint(base, addr_width));
            let cond = if end >= limit {
                above
            } else {
                above & addr.lt(c.uint(end, addr_width))
            };
            hit = hit | cond;
        } else {
            let cond = addr.geq(c.uint(base, addr_width)) & addr.lt(c.uint(end, addr_width));
            hit = hit | cond;
        }
    }
    hit
}

pub(crate) fn row_tag<'a>(cfg: &CacheConfig, addr_width: u32, row: Value<'a>) -> Value<'a> {
    let line_bits = cfg.line_bits();
    let row_width = cfg.row_width(addr_width);
    row.bits(row_width - 1, line_bits)
}

pub(crate) fn row_words<'a>(cfg: &CacheConfig, data_width: u32, row: Value<'a>) -> Vec<Value<'a>> {
    let line_bits = cfg.line_bits();
    let line = row.bits(line_bits - 1, 0);
    (0..cfg.line_beats(data_width))
        .map(|i| line.bits((i + 1) * data_width - 1, i * data_width))
        .collect()
}

pub(crate) fn concat_low_first<'a>(values: &[Value<'a>]) -> Value<'a> {
    assert!(!values.is_empty());
    values[1..]
        .iter()
        .fold(values[0], |low, &high| high.cat(low))
}

fn hits<'a>(
    cfg: &CacheConfig,
    addr_width: u32,
    rows: &[Value<'a>],
    vd: &[Value<'a>],
    tag: Value<'a>,
) -> Vec<Value<'a>> {
    (0..cfg.ways as usize)
        .map(|w| vd[w] & row_tag(cfg, addr_width, rows[w]).eq(tag))
        .collect()
}

fn way_of<'a>(c: &'a Circuit, cfg: &CacheConfig, hits: &[Value<'a>]) -> Value<'a> {
    let way_bits = cfg.way_bits();
    let cases: Vec<_> = hits
        .iter()
        .enumerate()
        .map(|(w, &hit)| (hit, c.uint(w as u64, way_bits)))
        .collect();
    mux_case(c.uint(0, way_bits), &cases)
}

fn word_of<'a>(
    cfg: &CacheConfig,
    _addr_width: u32,
    data_width: u32,
    rows: &[Value<'a>],
    way: Value<'a>,
    word: Value<'a>,
) -> Value<'a> {
    let words: Vec<_> = rows
        .iter()
        .map(|&row| {
            let beats = row_words(cfg, data_width, row);
            mux_tree(word, &beats)
        })
        .collect();
    mux_tree(way, &words)
}

pub(crate) fn stage<'a>(
    c: &'a Circuit,
    parameter: &CacheParameter,
    addr: Value<'a>,
    rows: &[Value<'a>],
    vd: &[Value<'a>],
) -> Stage<'a> {
    let cfg = &parameter.config;
    let addr_width = parameter.addr_width;
    let data_width = parameter.data_width;
    let view = addr_view(c, cfg, addr_width, data_width, addr);
    let tag = view.tag;
    let cacheable_hit = cacheable(c, addr_width, addr, &parameter.cacheable);
    let hit_ways = hits(cfg, addr_width, rows, vd, tag);
    let hit = hit_ways
        .iter()
        .fold(c.uint(0, 1), |acc, &line_hit| acc | line_hit)
        & cacheable_hit;
    let miss = !hit;
    let way = way_of(c, cfg, &hit_ways);
    let word = word_of(cfg, addr_width, data_width, rows, way, view.word);
    Stage {
        view,
        tag,
        cacheable_hit,
        hit,
        miss,
        way,
        word,
    }
}
