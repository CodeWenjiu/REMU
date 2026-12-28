use nzea::{Domain, Type::UInt, Value, when};

pub(super) struct ShiftFifo<'a> {
    depth: usize,
    entries: Vec<Vec<Value<'a>>>,
    valid: Vec<Value<'a>>,
    count: Value<'a>,
}

impl<'a> ShiftFifo<'a> {
    #[track_caller]
    pub(super) fn new(domain: Domain<'a>, name: &str, depth: u32, widths: &[u32]) -> Self {
        assert!(depth > 0, "shift FIFO depth must be positive");
        let c = domain.circuit();
        let depth = depth as usize;
        let len_width = u32::BITS - (depth as u32).leading_zeros();
        let zero = c.uint(0, len_width);
        let entries: Vec<Vec<Value<'a>>> = widths
            .iter()
            .enumerate()
            .map(|(field, &width)| {
                (0..depth)
                    .map(|entry| domain.reg(&format!("{name}F{field}_{entry}"), UInt(width)))
                    .collect()
            })
            .collect();
        let valid: Vec<Value<'a>> = (0..depth)
            .map(|entry| domain.reg_init(&format!("{name}Valid{entry}"), c.uint(0, 1)))
            .collect();
        let count = domain.reg_init(&format!("{name}Count"), zero);
        Self {
            depth,
            entries,
            valid,
            count,
        }
    }

    pub(super) fn count(&self) -> Value<'a> {
        self.count
    }

    pub(super) fn non_empty(&self) -> Value<'a> {
        self.valid[0]
    }

    pub(super) fn full(&self) -> Value<'a> {
        self.valid[self.depth - 1]
    }

    pub(super) fn head(&self, field: usize) -> Value<'a> {
        self.entries[field][0]
    }

    #[track_caller]
    pub(super) fn update(&self, push: Value<'a>, pop: Value<'a>, values: &[Value<'a>]) {
        assert_eq!(values.len(), self.entries.len());
        for (field, value) in values.iter().enumerate() {
            assert_eq!(
                value.width(),
                self.entries[field][0].width(),
                "shift FIFO field width mismatch"
            );
        }
        let zero_bit = push.zero();
        let one_bit = push.one();
        let one = self.count.one();
        let resize = push ^ pop;
        let grown = (self.count + one).bits(self.count.width() - 1, 0);
        let shrunk = (self.count - one).bits(self.count.width() - 1, 0);
        let next_count = push.mux(grown, shrunk);
        when(resize, || self.count.connect(next_count));
        for entry in 0..self.depth {
            let prev = if entry == 0 {
                one_bit
            } else {
                self.valid[entry - 1]
            };
            let next = if entry + 1 == self.depth {
                zero_bit
            } else {
                self.valid[entry + 1]
            };
            let next_valid = push.mux(prev, next);
            when(resize, || self.valid[entry].connect(next_valid));
            let fill = prev & (!self.valid[entry] | pop);
            when(fill, || {
                for field in 0..self.entries.len() {
                    let value = if entry + 1 == self.depth {
                        values[field]
                    } else {
                        next.mux(self.entries[field][entry + 1], values[field])
                    };
                    self.entries[field][entry].connect(value);
                }
            });
        }
    }
}
