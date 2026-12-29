mod domain;
mod memory;
mod names;
mod native;
mod ops;
mod sys;
mod trace;
mod types;
mod when;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub use domain::{Domain, DomainGuard, ResetPolarity};
pub use memory::{Memory, ReadPort, WritePort};
pub use names::NameScope;
pub use types::{Field, Port, Type, UIntPort};
pub use when::{When, when};

pub struct Circuit {
    module: Rc<native::Module>,
    interface: native::Interface,
    scopes: RefCell<Vec<sys::Block>>,
    domains: RefCell<Vec<Option<domain::Frame>>>,
    name_scopes: RefCell<Vec<Option<String>>>,
    declarations: RefCell<HashSet<String>>,
}

pub struct Definition<'a> {
    owner: &'a native::Module,
    interface: native::Interface,
}

pub struct Instance<'a> {
    ports: HashMap<String, Value<'a>>,
}

impl<'a> Instance<'a> {
    pub fn optional_signal(&self, name: &str) -> Option<Value<'a>> {
        self.ports.get(name).copied()
    }

    #[track_caller]
    pub fn signal(&self, name: &str) -> Value<'a> {
        self.optional_signal(name)
            .unwrap_or_else(|| panic!("unknown instance port {name}"))
    }
}

#[derive(Clone, Copy)]
pub struct Value<'a> {
    circuit: &'a Circuit,
    raw: sys::Value,
    scope: sys::Block,
}

impl Circuit {
    #[track_caller]
    pub fn new(name: &str, ports: &[UIntPort<'_>]) -> Self {
        let ports: Vec<_> = ports
            .iter()
            .map(|p| match *p {
                UIntPort::Input(name, w) => Port::Input(name, Type::UInt(w)),
                UIntPort::Output(name, w) => Port::Output(name, Type::UInt(w)),
            })
            .collect();
        Self::with_ports(name, &ports)
    }

    #[track_caller]
    pub fn with_ports(name: &str, ports: &[Port<'_>]) -> Self {
        Self::build(
            Rc::new(native::Module::new(name)),
            name,
            ports,
            native::ModuleKind::Top,
        )
    }

    #[track_caller]
    fn build(
        module: Rc<native::Module>,
        name: &str,
        ports: &[Port<'_>],
        kind: native::ModuleKind<'_>,
    ) -> Self {
        let interface = module.define(name, ports, kind);
        let declarations = module.trace.borrow().modules[&interface.name]
            .signals
            .values()
            .map(|signal| signal.rtl.clone())
            .chain(ports.iter().map(|port| port.name().to_owned()))
            .collect();
        Self {
            module,
            scopes: RefCell::new(vec![interface.body()]),
            domains: RefCell::new(Vec::new()),
            name_scopes: RefCell::new(Vec::new()),
            declarations: RefCell::new(declarations),
            interface,
        }
    }

    #[track_caller]
    pub fn define(
        &self,
        name: &str,
        ports: &[Port<'_>],
        build: impl FnOnce(&Circuit),
    ) -> Definition<'_> {
        let child = Self::build(
            self.module.clone(),
            name,
            ports,
            native::ModuleKind::Internal,
        );
        build(&child);
        Definition {
            owner: &self.module,
            interface: child.interface,
        }
    }

    #[track_caller]
    pub fn ext_module(
        &self,
        name: &str,
        defname: &str,
        ports: &[Port<'_>],
        parameters: &[(&str, u32)],
    ) -> Definition<'_> {
        let kind = native::ModuleKind::External {
            defname,
            parameters,
        };
        Definition {
            owner: &self.module,
            interface: self.module.define(name, ports, kind),
        }
    }

    #[track_caller]
    pub fn instance(&self, name: &str, definition: &Definition<'_>) -> Instance<'_> {
        assert!(
            std::ptr::eq(&*self.module, definition.owner),
            "module belongs to a different circuit"
        );
        assert!(!name.is_empty(), "instance name must not be empty");
        assert!(
            !self.trace_module().instances.contains_key(name),
            "duplicate instance {name} in {}",
            self.interface.name
        );
        let raw = self
            .module
            .instance(self.current(), name, &definition.interface);
        self.trace_module()
            .instances
            .insert(name.to_owned(), definition.interface.name.clone());
        self.reserve_declaration(name);
        let ports = raw
            .into_iter()
            .map(|(name, raw)| (name, self.value(raw)))
            .collect();
        Instance { ports }
    }

    fn current(&self) -> sys::Block {
        *self.scopes.borrow().last().unwrap()
    }

    #[track_caller]
    fn check(&self, value: Value<'_>) {
        assert!(
            std::ptr::eq(self, value.circuit),
            "values belong to different circuits"
        );
        assert!(
            self.scopes.borrow().contains(&value.scope),
            "value escaped its conditional block"
        );
    }

    fn value(&self, raw: sys::Value) -> Value<'_> {
        Value {
            circuit: self,
            scope: self.current(),
            raw,
        }
    }

    #[track_caller]
    pub fn port(&self, index: usize) -> Value<'_> {
        Value {
            circuit: self,
            scope: self.interface.body(),
            raw: self.interface.port(index),
        }
    }

    #[track_caller]
    pub fn signal(&self, name: &str) -> Value<'_> {
        self.port(self.interface.index(name))
    }

    pub fn optional_signal(&self, name: &str) -> Option<Value<'_>> {
        self.interface
            .find_index(name)
            .map(|index| self.port(index))
    }

    #[track_caller]
    pub fn uint(&self, value: u64, width: u32) -> Value<'_> {
        assert!(
            width >= 64 - value.leading_zeros(),
            "{value} does not fit UInt({width})"
        );
        self.value(
            self.module
                .constant(self.current(), Type::UInt(width), value as i64),
        )
    }

    #[track_caller]
    pub fn sint(&self, value: i64, width: u32) -> Value<'_> {
        let sign_bits = if value < 0 {
            value.leading_ones()
        } else {
            value.leading_zeros()
        };
        assert!(width > 64 - sign_bits, "{value} does not fit SInt({width})");
        self.value(
            self.module
                .constant(self.current(), Type::SInt(width), value),
        )
    }

    #[track_caller]
    pub fn wire(&self, ty: Type) -> Value<'_> {
        self.wire_named(&self.unique_typed_name("wire", &ty), ty)
    }

    #[track_caller]
    pub fn wire_named(&self, name: &str, ty: Type) -> Value<'_> {
        self.reserve_signal(name, &ty);
        self.value(
            self.module
                .declare(self.current(), "firrtl.wire", name, ty, &[]),
        )
    }

    #[track_caller]
    pub fn reg_with_clock(&self, ty: Type, clock: Value<'_>) -> Value<'_> {
        self.reg_with_clock_named(&self.unique_typed_name("reg", &ty), ty, clock)
    }

    #[track_caller]
    pub fn reg_with_clock_named(&self, name: &str, ty: Type, clock: Value<'_>) -> Value<'_> {
        self.check(clock);
        assert_eq!(clock.ty(), Type::Clock, "register requires a clock");
        self.reserve_signal(name, &ty);
        self.trace_internal(name, &ty);
        self.value(
            self.module
                .declare(self.current(), "firrtl.reg", name, ty, &[clock.raw]),
        )
    }

    pub fn verify(&self) -> bool {
        self.module.verify()
    }

    pub fn mlir(&self) -> String {
        self.module.text()
    }

    pub fn bytecode(&self) -> Vec<u8> {
        self.module.bytecode()
    }
}

impl<'a> Value<'a> {
    #[track_caller]
    pub fn circuit(self) -> &'a Circuit {
        self.circuit.check(self);
        self.circuit
    }

    pub fn ty(self) -> Type {
        native::type_of(self.raw)
    }

    pub fn width(self) -> u32 {
        self.ty().width()
    }

    #[track_caller]
    pub fn uint_like(self, value: u64) -> Self {
        let c = self.circuit();
        let Type::UInt(width) = self.ty() else {
            panic!("uint_like requires a UInt");
        };
        c.uint(value, width)
    }

    #[track_caller]
    fn small_literal(self, value: u8) -> Self {
        let c = self.circuit();
        match self.ty() {
            Type::UInt(width) => c.uint(value.into(), width),
            Type::SInt(width) => c.sint(value.into(), width),
            _ => panic!("expected a UInt or SInt for an integer literal"),
        }
    }

    #[track_caller]
    pub fn zero(self) -> Self {
        self.small_literal(0)
    }

    #[track_caller]
    pub fn one(self) -> Self {
        self.small_literal(1)
    }

    #[track_caller]
    pub fn node(self, name: &str) -> Self {
        self.node_with_attributes(name, &[])
    }

    #[track_caller]
    pub fn dont_touch(self, name: &str) -> Self {
        self.node_with_attributes(name, &[("keep", None)])
    }

    #[track_caller]
    pub fn node_with_attributes(self, name: &str, attributes: &[(&str, Option<&str>)]) -> Self {
        let c = self.circuit;
        c.check(self);
        c.reserve_declaration(name);
        if !attributes.is_empty() {
            c.trace_internal(name, &self.ty());
        }
        c.value(c.module.node(c.current(), name, self.raw, attributes))
    }

    #[track_caller]
    pub fn connect(self, source: Self) {
        Self::connect_all(&[(self, source)]);
    }

    #[track_caller]
    pub fn connect_all(pairs: &[(Self, Self)]) {
        let Some((first, _)) = pairs.first() else {
            return;
        };
        let circuit = first.circuit;
        for &(dest, src) in pairs {
            circuit.check(dest);
            circuit.check(src);
            native::Module::check_connection(dest.raw, src.raw);
        }
        let block = circuit.current();
        for &(dest, src) in pairs {
            circuit.module.connect(block, dest.raw, src.raw);
        }
    }
}
