use crate::{Circuit, Field, Port, Type};
use nzea_trace::{Direction, Encoding, Module, Protocol, Signal, Trace};
use std::cell::RefMut;

impl Circuit {
    pub fn trace(&self) -> Trace {
        self.module.trace.borrow().clone()
    }

    pub(super) fn trace_module(&self) -> RefMut<'_, Module> {
        RefMut::map(self.module.trace.borrow_mut(), |trace| {
            trace.modules.get_mut(&self.interface.name).unwrap()
        })
    }

    pub(super) fn trace_internal(&self, name: &str, ty: &Type) {
        describe_type(&mut self.trace_module(), name, ty, Direction::Internal);
    }

    pub fn trace_enum(
        &self,
        name: &str,
        width: u32,
        variants: &[(&str, u64)],
        register: Option<&str>,
    ) {
        let mut module = self.trace_module();
        let encoding = module
            .enums
            .entry(name.to_owned())
            .or_insert_with(|| Encoding {
                width,
                variants: variants.iter().map(|&(k, v)| (k.to_owned(), v)).collect(),
            });
        assert!(
            encoding.width == width
                && encoding.variants.len() == variants.len()
                && variants
                    .iter()
                    .all(|&(k, v)| encoding.variants.get(k) == Some(&v)),
            "conflicting enum definitions for {name}"
        );
        if let Some(reg) = register {
            let signal = module.signals.get_mut(reg).expect("unknown enum register");
            assert_eq!(signal.width, width, "enum register width mismatch");
            signal.enum_name = Some(name.to_owned());
        }
    }
}

pub(super) fn describe(ports: &[Port<'_>]) -> Module {
    let mut module = Module::default();
    for port in ports {
        let direction = match port {
            Port::Input(..) => Direction::Input,
            Port::Output(..) => Direction::Output,
        };
        describe_type(&mut module, port.name(), port.ty(), direction);
    }
    module
}

fn protocol(fields: &[Field]) -> Option<Protocol> {
    let flag = |f: &Field, name: &str, flip| {
        f.name == name && f.flip == flip && matches!(f.ty, Type::Bool | Type::UInt(1))
    };
    let payload = |f: &Field| f.name == "bits" && !f.flip;
    match fields {
        [v, r, b] if flag(v, "valid", false) && flag(r, "ready", true) && payload(b) => {
            Some(Protocol::Decoupled)
        }
        [v, b] if flag(v, "valid", false) && payload(b) => Some(Protocol::Valid),
        _ => None,
    }
}

fn describe_type(module: &mut Module, path: &str, ty: &Type, direction: Direction) {
    match ty {
        Type::Bundle(fields) => {
            if let Some(protocol) = protocol(fields) {
                module.channels.insert(path.to_owned(), protocol);
            }
            for field in fields {
                let dir = match (direction, field.flip) {
                    (Direction::Input, true) => Direction::Output,
                    (Direction::Output, true) => Direction::Input,
                    _ => direction,
                };
                describe_type(module, &format!("{path}.{}", field.name), &field.ty, dir);
            }
        }
        Type::Vector(_, _) if direction == Direction::Internal => {}
        Type::Vector(element, count) => {
            for index in 0..*count {
                describe_type(module, &format!("{path}.{index}"), element, direction);
            }
        }
        _ => {
            module.signals.insert(
                path.to_owned(),
                Signal {
                    rtl: path.replace('.', "_"),
                    width: ty.width(),
                    direction,
                    enum_name: None,
                },
            );
        }
    }
}
