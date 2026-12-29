use crate::{CacheIo, DCache, ICache};
use nzea::{Adapter, Endpoint, Endpoints, Generator};
use rtl_common::fabric::LiteBusPort;

#[track_caller]
fn attach<'a>(
    cache: impl Generator<Io<'a> = CacheIo<'a>>,
    input: LiteBusPort<'a>,
) -> LiteBusPort<'a> {
    let io = cache.instantiate(input.value().circuit());
    input.to(io.top);
    io.bottom
}

impl<'a> Adapter<LiteBusPort<'a>> for ICache {
    fn adapt(self, input: LiteBusPort<'a>, _: &Endpoints<LiteBusPort<'a>>) -> LiteBusPort<'a> {
        attach(self, input)
    }
}

impl<'a> Adapter<LiteBusPort<'a>> for DCache {
    fn adapt(self, input: LiteBusPort<'a>, _: &Endpoints<LiteBusPort<'a>>) -> LiteBusPort<'a> {
        attach(self, input)
    }
}
