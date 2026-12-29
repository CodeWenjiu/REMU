use crate::{Domain, Field, Type, Value};

#[must_use]
pub struct Memory<'a> {
    pub reader: ReadPort<'a>,
    pub writer: WritePort<'a>,
}

pub struct ReadPort<'a>(Value<'a>);
pub struct WritePort<'a>(Value<'a>);

impl Type {
    #[track_caller]
    fn mask_type(&self) -> Type {
        match self {
            Type::Bool | Type::UInt(1..) | Type::SInt(1..) => Type::Bool,
            Type::Vector(element, count) if *count > 0 => element.mask_type().vector(*count),
            Type::Bundle(fields) if !fields.is_empty() => Type::Bundle(
                fields
                    .iter()
                    .map(|field| {
                        assert!(!field.flip, "memory payload must be passive");
                        Field::aligned(&field.name, field.ty.mask_type())
                    })
                    .collect(),
            ),
            _ => panic!("invalid memory payload {self:?}"),
        }
    }
}

impl<'a> Domain<'a> {
    #[track_caller]
    pub fn mem(self, name: &str, depth: u32, data: Type) -> Memory<'a> {
        self.memory(name, depth, data, false)
    }

    #[track_caller]
    pub fn sync_read_mem(self, name: &str, depth: u32, data: Type) -> Memory<'a> {
        self.memory(name, depth, data, true)
    }

    #[track_caller]
    fn memory(self, name: &str, depth: u32, data: Type, synchronous: bool) -> Memory<'a> {
        assert!(depth > 0, "memory depth must be positive");
        let c = self.circuit;
        c.check(self.clock);
        let mask = data.mask_type();
        c.reserve_declaration(name);
        let [r, w] = c
            .module
            .memory(c.current(), name, depth, data, mask, synchronous);
        let reader = c.value(r);
        let writer = c.value(w);
        reader.field("clk").connect(self.clock);
        writer.field("clk").connect(self.clock);
        Memory {
            reader: ReadPort(reader),
            writer: WritePort(writer),
        }
    }
}

impl<'a> ReadPort<'a> {
    #[track_caller]
    pub fn read(self, address: Value<'_>, enable: Value<'_>) -> Value<'a> {
        assert!(
            self.0.circuit.current() == self.0.scope,
            "use the read enable instead of a conditional port binding"
        );
        self.0.field("addr").connect(address);
        self.0.field("en").connect(enable);
        self.0.field("data")
    }
}

fn enable_all(mask: Value<'_>, one: Value<'_>) {
    match mask.ty() {
        Type::Vector(_, count) => {
            for i in 0..count {
                enable_all(mask.index(i), one);
            }
        }
        Type::Bundle(fields) => {
            for field in fields {
                enable_all(mask.field(&field.name), one);
            }
        }
        _ => mask.connect(one),
    }
}

impl<'a> WritePort<'a> {
    #[track_caller]
    fn bind(self, address: Value<'_>, data: Value<'_>, enable: Value<'_>) -> Value<'a> {
        assert!(
            self.0.circuit.current() == self.0.scope,
            "use the write enable instead of a conditional port binding"
        );
        self.0.field("addr").connect(address);
        self.0.field("en").connect(enable);
        self.0.field("data").connect(data);
        self.0.field("mask")
    }

    #[track_caller]
    pub fn write(self, address: Value<'_>, data: Value<'_>, enable: Value<'_>) {
        let mask = self.bind(address, data, enable);
        enable_all(mask, mask.circuit.uint(1, 1));
    }

    #[track_caller]
    pub fn write_masked(
        self,
        address: Value<'_>,
        data: Value<'_>,
        enable: Value<'_>,
        mask: Value<'_>,
    ) {
        self.bind(address, data, enable).connect(mask);
    }
}
