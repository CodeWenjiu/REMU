use nzea::{Value, mux_case, mux_tree};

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

pub(crate) fn addr_view<'a>(parameter: &CacheParameter, addr: Value<'a>) -> View<'a> {
    let cfg = &parameter.config;
    let addr_width = parameter.addr_width;
    let data_width = parameter.data_width;
    let index_bits = cfg.index_bits();
    let offset_bits = cfg.offset_bits();
    let byte_bits = log2_ceil(data_width / 8);
    let tag = addr.bits(addr_width - 1, index_bits + offset_bits);
    let set = addr.bits(index_bits + offset_bits - 1, offset_bits);
    let word = if cfg.word_off_bits(data_width) == 0 {
        addr.circuit().uint(0, 1)
    } else {
        addr.bits(offset_bits - 1, byte_bits)
    };
    View { tag, set, word }
}

pub(crate) fn refill_addr<'a>(
    parameter: &CacheParameter,
    view: View<'a>,
    cacheable: Value<'a>,
) -> Value<'a> {
    let cfg = &parameter.config;
    let c = view.tag.circuit();
    let base = view.tag.cat(view.set);
    let line = base.cat(c.uint(0, cfg.offset_bits()));
    let mut word = base;
    if cfg.word_off_bits(parameter.data_width) > 0 {
        word = word.cat(view.word);
    }
    let byte_bits = log2_ceil(parameter.data_width / 8);
    if byte_bits > 0 {
        word = word.cat(c.uint(0, byte_bits));
    }
    cacheable.mux(line, word)
}

fn cacheable<'a>(addr: Value<'a>, ranges: &[AddrRange]) -> Value<'a> {
    let addr_width = addr.width();
    let mut hit = addr.circuit().uint(0, 1);
    for range in ranges {
        let base = range.base;
        let end = range.end_exclusive();
        if addr_width < 64 {
            let limit = 1u64 << addr_width;
            if base >= limit {
                continue;
            }
            let above = addr.geq_uint(base);
            let cond = if end >= limit {
                above
            } else {
                above & addr.lt_uint(end)
            };
            hit = hit | cond;
        } else {
            let cond = addr.geq_uint(base) & addr.lt_uint(end);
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

pub(crate) fn concat_low_first<'a>(values: impl IntoIterator<Item = Value<'a>>) -> Value<'a> {
    values
        .into_iter()
        .reduce(|low, high| high.cat(low))
        .expect("cannot concatenate an empty sequence")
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

fn way_of<'a>(cfg: &CacheConfig, hits: &[Value<'a>]) -> Value<'a> {
    let c = hits[0].circuit();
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
    parameter: &CacheParameter,
    addr: Value<'a>,
    rows: &[Value<'a>],
    vd: &[Value<'a>],
) -> Stage<'a> {
    let cfg = &parameter.config;
    let addr_width = parameter.addr_width;
    let data_width = parameter.data_width;
    let view = addr_view(parameter, addr);
    let tag = view.tag;
    let cacheable_hit = cacheable(addr, &parameter.cacheable);
    let hit_ways = hits(cfg, addr_width, rows, vd, tag);
    let hit = hit_ways
        .iter()
        .fold(cacheable_hit.zero(), |acc, &line_hit| acc | line_hit)
        & cacheable_hit;
    let miss = !hit;
    let way = way_of(cfg, &hit_ways);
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
