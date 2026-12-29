use super::{StatRegion, StatScope};
use nzea::{Decoupled, Value};
use std::ops::Deref;

pub trait ChannelEvents<'a> {
    fn stall(&self) -> Value<'a>;
    fn idle(&self) -> Value<'a>;
}

impl<'a, B> ChannelEvents<'a> for Decoupled<'a, B> {
    fn stall(&self) -> Value<'a> {
        self.valid & !self.ready
    }

    fn idle(&self) -> Value<'a> {
        !self.valid
    }
}

pub trait StatEvent {
    #[track_caller]
    fn record(self, scope: &StatScope, region: &StatRegion, name: &str, doc: &str);
}

impl StatEvent for Value<'_> {
    fn record(self, scope: &StatScope, region: &StatRegion, name: &str, doc: &str) {
        scope.count(name, self, region, doc);
    }
}

struct Sample<'a>(Value<'a>);

pub fn sample(value: Value<'_>) -> impl StatEvent {
    Sample(value)
}

impl StatEvent for Sample<'_> {
    fn record(self, scope: &StatScope, region: &StatRegion, name: &str, doc: &str) {
        let c = self.0.circuit();
        scope
            .counter_in_domain(c, name, region, doc)
            .set(c.uint(1, 1), self.0);
    }
}

struct Channel<'a> {
    fire: Value<'a>,
    stall: Value<'a>,
    idle: Value<'a>,
}

pub fn channel<'a, B: Copy + 'a>(port: impl Deref<Target = Decoupled<'a, B>>) -> impl StatEvent {
    Channel {
        fire: port.fire(),
        stall: port.stall(),
        idle: port.idle(),
    }
}

impl StatEvent for Channel<'_> {
    fn record(self, scope: &StatScope, region: &StatRegion, name: &str, doc: &str) {
        scope.count(name, self.fire, region, doc);
        scope.count(
            &format!("{name}_stall"),
            self.stall,
            region,
            &format!("cycles {name} is valid but not ready"),
        );
        scope.count(
            &format!("{name}_idle"),
            self.idle,
            region,
            &format!("cycles {name} is not valid"),
        );
    }
}

struct Rule<'a> {
    expr: &'a str,
    unit: &'a str,
    digits: u32,
}

pub fn rule<'a>(expr: &'a str, unit: &'a str, digits: u32) -> impl StatEvent {
    Rule { expr, unit, digits }
}

impl StatEvent for Rule<'_> {
    fn record(self, scope: &StatScope, region: &StatRegion, name: &str, doc: &str) {
        scope.rule(name, self.expr, region, self.unit, self.digits, doc);
    }
}

#[macro_export]
macro_rules! stats {
    ($first:ident $(.$part:ident)+ $(($region_doc:literal))? {
        $($(#[when($enabled:expr)])? $name:ident $(($doc:literal))? => $event:expr),+ $(,)?
    }) => {{
        if $crate::stat::active() {
            let [path @ .., region] = [stringify!($first), $(stringify!($part)),+];
            let scope = $crate::stat::StatScope::new(path.map(str::to_owned).into());
            let region = $crate::stat::StatRegion::new(region, concat!($($region_doc)?));
            $(
                $(if $enabled)? {
                    $crate::stat::StatEvent::record(
                        $event, &scope, &region, stringify!($name), concat!($($doc)?)
                    );
                }
            )+
        }
    }};
}

pub use stats;
