use std::collections::{HashMap, HashSet};

use super::{Module, ResultType, block, location};
use crate::{Port, sys::*};

pub(crate) enum ModuleKind<'a> {
    Top,
    Internal,
    External {
        defname: &'a str,
        parameters: &'a [(&'a str, u32)],
    },
}

pub(crate) struct Interface {
    body: Option<Block>,
    pub(crate) name: String,
    indices: HashMap<String, usize>,
    types: Vec<Type>,
    names: Attribute,
    directions: Attribute,
}

impl Interface {
    pub(crate) fn body(&self) -> Block {
        self.body.expect("external modules have no body")
    }

    #[track_caller]
    pub(crate) fn port(&self, index: usize) -> Value {
        unsafe {
            assert!(
                index < mlirBlockGetNumArguments(self.body()) as usize,
                "invalid port index {index}"
            );
            mlirBlockGetArgument(self.body(), index as isize)
        }
    }

    pub(crate) fn find_index(&self, name: &str) -> Option<usize> {
        self.indices.get(name).copied()
    }

    pub(crate) fn root_name(&self, mut value: Value) -> Option<&str> {
        unsafe {
            let name = loop {
                if mlirValueIsABlockArgument(value) {
                    let index = mlirBlockArgumentGetArgNumber(value);
                    break mlirArrayAttrGetElement(self.names, index);
                }
                let op = mlirOpResultGetOwner(value);
                let id = mlirIdentifierStr(mlirOperationGetName(op));
                match std::slice::from_raw_parts(id.data.cast::<u8>(), id.length) {
                    b"firrtl.subfield" | b"firrtl.subindex" | b"firrtl.subaccess" => {
                        value = mlirOperationGetOperand(op, 0);
                    }
                    b"firrtl.instance" => {
                        let ports = mlirOperationGetAttributeByName(op, "portNames".into());
                        break mlirArrayAttrGetElement(ports, mlirOpResultGetResultNumber(value));
                    }
                    b"firrtl.wire" | b"firrtl.reg" | b"firrtl.regreset" | b"firrtl.node" => {
                        break mlirOperationGetAttributeByName(op, "name".into());
                    }
                    _ => return None,
                }
            };
            let s = mlirStringAttrGetValue(name);
            if s.length == 0 {
                return None;
            }
            std::str::from_utf8(std::slice::from_raw_parts(s.data.cast(), s.length)).ok()
        }
    }

    #[track_caller]
    pub(crate) fn index(&self, name: &str) -> usize {
        self.find_index(name)
            .unwrap_or_else(|| panic!("unknown port {name} on {}", self.name))
    }
}

impl Module {
    #[track_caller]
    pub(crate) fn define(&self, name: &str, ports: &[Port<'_>], kind: ModuleKind<'_>) -> Interface {
        let name = self.unique_definition_name(name);
        let mut indices = HashMap::with_capacity(ports.len());
        for (i, port) in ports.iter().enumerate() {
            assert!(
                indices.insert(port.name().to_owned(), i).is_none(),
                "duplicate port {}",
                port.name()
            );
        }
        let types: Vec<_> = ports.iter().map(|p| self.ty(p.ty())).collect();
        let type_attrs: Vec<_> = types
            .iter()
            .map(|&ty| unsafe { mlirTypeAttrGet(ty) })
            .collect();
        let names: Vec<_> = ports.iter().map(|p| self.string(p.name())).collect();
        let names = self.array(&names);
        let directions: Vec<_> = ports
            .iter()
            .map(|p| match p {
                Port::Input(..) => Direction::Input,
                Port::Output(..) => Direction::Output,
            })
            .collect();
        let directions =
            unsafe { firrtlAttrGetPortDirs(self.context, ports.len(), directions.as_ptr()) };
        let locations =
            vec![unsafe { mlirLocationGetAttribute(location(self.context)) }; ports.len()];
        let empty = self.array(&[]);
        const INTERNAL: i32 = 0;
        const SCALARIZED: i32 = 1;
        let convention = if matches!(kind, ModuleKind::Internal) {
            INTERNAL
        } else {
            SCALARIZED
        };
        let mut attrs = vec![
            ("sym_name", self.string(&name)),
            ("convention", unsafe {
                firrtlAttrGetConvention(self.context, convention)
            }),
            ("portNames", names),
            ("portTypes", self.array(&type_attrs)),
            ("portDirections", directions),
            ("portLocations", self.array(&locations)),
            ("portAnnotations", empty),
            ("portSymbols", empty),
            ("annotations", empty),
            ("domainInfo", empty),
            ("layers", empty),
        ];
        if !matches!(kind, ModuleKind::Top) {
            attrs.push(("sym_visibility", self.string("private")));
        }
        let (opcode, arguments) = match kind {
            ModuleKind::External {
                defname,
                parameters,
            } => {
                let mut seen = HashSet::new();
                let params: Vec<_> = parameters
                    .iter()
                    .map(|&(key, value)| {
                        assert!(seen.insert(key), "duplicate external parameter {key}");
                        unsafe {
                            let ty = mlirIntegerTypeUnsignedGet(self.context, 32);
                            let id = mlirIdentifierGet(self.context, key.into());
                            firrtlAttrGetParamDecl(
                                self.context,
                                id,
                                ty,
                                mlirIntegerAttrGet(ty, value.into()),
                            )
                        }
                    })
                    .collect();
                attrs.extend([
                    ("defname", self.string(defname)),
                    ("parameters", self.array(&params)),
                    ("knownLayers", empty),
                    ("externalRequirements", empty),
                ]);
                ("firrtl.extmodule", None)
            }
            _ => ("firrtl.module", Some(types.as_slice())),
        };
        self.trace
            .borrow_mut()
            .modules
            .insert(name.clone(), crate::trace::describe(ports));
        let op = self.append(
            self.body,
            opcode,
            &[],
            &attrs,
            ResultType::None,
            &[arguments],
        );
        Interface {
            body: arguments.map(|_| block(op, 0)),
            name,
            indices,
            types,
            names,
            directions,
        }
    }

    #[track_caller]
    pub(crate) fn instance(
        &self,
        parent: Block,
        name: &str,
        interface: &Interface,
    ) -> Vec<(String, Value)> {
        const INTERESTING_NAME: i32 = 1;
        let empty = self.array(&[]);
        let per_port = self.array(&vec![empty; interface.types.len()]);
        let attrs = [
            ("name", self.string(name)),
            ("nameKind", unsafe {
                firrtlAttrGetNameKind(self.context, INTERESTING_NAME)
            }),
            ("moduleName", unsafe {
                mlirFlatSymbolRefAttrGet(self.context, interface.name.as_str().into())
            }),
            ("portNames", interface.names),
            ("portDirections", interface.directions),
            ("portAnnotations", per_port),
            ("domainInfo", per_port),
            ("annotations", empty),
            ("layers", empty),
        ];
        let op = self.append(
            parent,
            "firrtl.instance",
            &[],
            &attrs,
            ResultType::Explicit(&interface.types),
            &[],
        );
        interface
            .indices
            .iter()
            .map(|(name, &index)| {
                (name.clone(), unsafe {
                    mlirOperationGetResult(op, index as isize)
                })
            })
            .collect()
    }
}
