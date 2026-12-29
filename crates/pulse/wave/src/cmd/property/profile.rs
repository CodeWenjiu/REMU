use std::time::Instant;

#[derive(Default)]
pub(super) struct Profile {
    last: Option<Instant>,
    times: Vec<(&'static str, u128)>,
}

impl Profile {
    pub(super) fn start() -> Self {
        Self {
            last: std::env::var_os("PULSE_PROFILE").map(|_| Instant::now()),
            times: Vec::new(),
        }
    }
    pub(super) fn measure<T>(&mut self, stage: &'static str, f: impl FnOnce() -> T) -> T {
        let Some(_) = self.last else { return f() };
        let start = Instant::now();
        let result = f();
        let ns = start.elapsed().as_nanos();
        if let Some((_, total)) = self.times.iter_mut().find(|(key, _)| *key == stage) {
            *total += ns;
        } else {
            self.times.push((stage, ns));
        }
        result
    }
    pub(super) fn mark(&mut self, stage: &'static str) {
        if let Some(last) = &mut self.last {
            let now = Instant::now();
            self.times
                .push((stage, now.duration_since(*last).as_nanos()));
            *last = now;
        }
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if !self.times.is_empty() {
            let ns: std::collections::BTreeMap<_, _> = self.times.iter().copied().collect();
            eprintln!("pulse.profile {}", serde_json::json!(ns));
        }
    }
}
