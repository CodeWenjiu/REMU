remu_macro::mod_prv!(interface, memory, types);

pub(super) use interface::{Interface, ModuleKind};
pub(super) use types::{field_index, type_of, vector_len};

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::Location as Caller;

use super::{Type as DataType, sys::*};

pub(super) struct Module {
    context: Context,
    root: crate::sys::Module,
    body: Block,
    pub(super) trace: RefCell<nzea_trace::Trace>,
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            mlirModuleDestroy(self.root);
            mlirContextDestroy(self.context);
        }
    }
}

enum ResultType<'a> {
    None,
    Infer,
    Explicit(&'a [Type]),
}

#[track_caller]
fn location(context: Context) -> Location {
    let caller = Caller::caller();
    unsafe {
        mlirLocationFileLineColGet(
            context,
            caller.file().into(),
            caller.line(),
            caller.column(),
        )
    }
}

fn block(op: Operation, index: isize) -> Block {
    unsafe { mlirRegionGetFirstBlock(mlirOperationGetRegion(op, index)) }
}

impl Module {
    #[track_caller]
    pub(super) fn new(name: &str) -> Self {
        let mut module = unsafe {
            let context = mlirContextCreate();
            mlirDialectHandleLoadDialect(mlirGetDialectHandle__firrtl__(), context);
            mlirDialectHandleLoadDialect(mlirGetDialectHandle__sv__(), context);
            let root = mlirModuleCreateEmpty(location(context));
            Self {
                context,
                root,
                body: mlirModuleGetBody(root),
                trace: RefCell::new(nzea_trace::Trace::new(name)),
            }
        };
        let name = module.string(name);
        let empty = module.array(&[]);
        let circuit = module.append(
            module.body,
            "firrtl.circuit",
            &[],
            &[("name", name), ("annotations", empty)],
            ResultType::None,
            &[Some(&[])],
        );
        module.body = block(circuit, 0);
        module
    }

    fn string(&self, value: &str) -> Attribute {
        unsafe { mlirStringAttrGet(self.context, value.into()) }
    }

    fn array(&self, items: &[Attribute]) -> Attribute {
        unsafe { mlirArrayAttrGet(self.context, items.len() as isize, items.as_ptr()) }
    }

    #[track_caller]
    fn append(
        &self,
        parent: Block,
        name: &str,
        operands: &[Value],
        attrs: &[(&str, Attribute)],
        result: ResultType<'_>,
        regions: &[Option<&[Type]>],
    ) -> Operation {
        let loc = location(self.context);
        unsafe {
            let mut state = mlirOperationStateGet(name.into(), loc);
            if !operands.is_empty() {
                mlirOperationStateAddOperands(
                    &mut state,
                    operands.len() as isize,
                    operands.as_ptr(),
                );
            }
            if !attrs.is_empty() {
                let attrs: Vec<_> = attrs
                    .iter()
                    .map(|&(key, attribute)| NamedAttribute {
                        name: mlirIdentifierGet(self.context, key.into()),
                        attribute,
                    })
                    .collect();
                mlirOperationStateAddAttributes(&mut state, attrs.len() as isize, attrs.as_ptr());
            }
            match result {
                ResultType::None => (),
                ResultType::Infer => mlirOperationStateEnableResultTypeInference(&mut state),
                ResultType::Explicit(types) => {
                    mlirOperationStateAddResults(&mut state, types.len() as isize, types.as_ptr())
                }
            }
            for args in regions {
                let region = mlirRegionCreate();
                if let Some(args) = args {
                    let locs = vec![loc; args.len()];
                    let body = mlirBlockCreate(args.len() as isize, args.as_ptr(), locs.as_ptr());
                    mlirRegionAppendOwnedBlock(region, body);
                }
                mlirOperationStateAddOwnedRegions(&mut state, 1, &region);
            }
            let op = mlirOperationCreate(&mut state);
            assert!(!op.0.is_null(), "CIRCT failed to construct {name}");
            mlirBlockAppendOwnedOperation(parent, op);
            op
        }
    }

    #[track_caller]
    pub(super) fn expr(
        &self,
        parent: Block,
        name: &str,
        operands: &[Value],
        params: &[(&str, u32)],
    ) -> Value {
        let attrs: Vec<_> = params
            .iter()
            .map(|&(key, value)| {
                assert!(i32::try_from(value).is_ok(), "{key} exceeds i32");
                (key, unsafe {
                    mlirIntegerAttrGet(mlirIntegerTypeGet(self.context, 32), value.into())
                })
            })
            .collect();
        let op = self.append(parent, name, operands, &attrs, ResultType::Infer, &[]);
        unsafe { mlirOperationGetResult(op, 0) }
    }

    fn interesting_name(&self) -> Attribute {
        const INTERESTING_NAME: i32 = 1;
        unsafe { firrtlAttrGetNameKind(self.context, INTERESTING_NAME) }
    }

    fn dont_touch_annotation(&self) -> Attribute {
        let class = NamedAttribute {
            name: unsafe { mlirIdentifierGet(self.context, "class".into()) },
            attribute: self.string("firrtl.transforms.DontTouchAnnotation"),
        };
        unsafe { mlirDictionaryAttrGet(self.context, 1, &class) }
    }

    #[track_caller]
    pub(super) fn node(
        &self,
        parent: Block,
        name: &str,
        input: Value,
        attributes: &[(&str, Option<&str>)],
    ) -> Value {
        let ty = unsafe { mlirValueGetType(input) };
        assert!(
            unsafe { firrtlTypeIsPassive(ty) },
            "node requires a passive input"
        );
        assert!(!name.is_empty(), "node name must not be empty");
        let mut attrs = vec![
            ("name", self.string(name)),
            ("nameKind", self.interesting_name()),
        ];
        if attributes.is_empty() {
            attrs.push(("annotations", self.array(&[])));
        } else {
            // FIRRTL must keep the declaration for the SV attributes to reach the synthesizer.
            attrs.push(("annotations", self.array(&[self.dont_touch_annotation()])));
            let sv: Vec<_> = attributes
                .iter()
                .map(|&(key, expr)| {
                    assert!(!key.is_empty(), "empty Verilog attribute name");
                    let expression = expr.map(StringRef::from).unwrap_or(StringRef {
                        data: std::ptr::null(),
                        length: 0,
                    });
                    unsafe { svSVAttributeAttrGet(self.context, key.into(), expression, false) }
                })
                .collect();
            attrs.push(("sv.attributes", self.array(&sv)));
        }
        let op = self.append(
            parent,
            "firrtl.node",
            &[input],
            &attrs,
            ResultType::Explicit(&[ty]),
            &[],
        );
        unsafe { mlirOperationGetResult(op, 0) }
    }

    #[track_caller]
    pub(super) fn declare(
        &self,
        parent: Block,
        op: &str,
        name: &str,
        ty: DataType,
        operands: &[Value],
    ) -> Value {
        let mut attrs = vec![
            ("name", self.string(name)),
            ("nameKind", self.interesting_name()),
            ("annotations", self.array(&[])),
        ];
        if let [_, reset, _] = operands
            && type_of(*reset) == DataType::AsyncReset
        {
            // FIRRTLDeclarations.td: resetType, not the reset operand, selects asynchronous reset.
            let async_reset =
                unsafe { mlirIntegerAttrGet(mlirIntegerTypeGet(self.context, 32), 1) };
            attrs.push(("resetType", async_reset));
        }
        let op = self.append(
            parent,
            op,
            operands,
            &attrs,
            ResultType::Explicit(&[self.ty(&ty)]),
            &[],
        );
        unsafe { mlirOperationGetResult(op, 0) }
    }

    #[track_caller]
    pub(super) fn constant(&self, parent: Block, ty: DataType, value: i64) -> Value {
        let width = ty.width();
        assert!(
            (1..1 << 24).contains(&width),
            "invalid MLIR integer width {width}"
        );
        unsafe {
            let int_ty = match ty {
                DataType::SInt(_) => mlirIntegerTypeSignedGet(self.context, width),
                _ => mlirIntegerTypeUnsignedGet(self.context, width),
            };
            let attr = if width > 64 && value < 0 && matches!(ty, DataType::UInt(_)) {
                // mlirIntegerAttrGet sign-extends its i64 even for a wider unsigned destination.
                let text = (value as u64).to_string();
                firrtlAttrGetIntegerFromString(int_ty, width, text.as_str().into(), 10)
            } else {
                mlirIntegerAttrGet(int_ty, value)
            };
            let attrs = [("value", attr)];
            let result = firrtlTypeGetConstType(self.ty(&ty), true);
            let op = self.append(
                parent,
                "firrtl.constant",
                &[],
                &attrs,
                ResultType::Explicit(&[result]),
                &[],
            );
            mlirOperationGetResult(op, 0)
        }
    }

    #[track_caller]
    pub(super) fn mux(&self, parent: Block, sel: Value, yes: Value, no: Value) -> Value {
        unsafe {
            // Connect equivalence is directional for const types, but either mux arm can be constant.
            let high = firrtlTypeGetConstType(mlirValueGetType(yes), false);
            let low = firrtlTypeGetConstType(mlirValueGetType(no), false);
            assert!(
                firrtlTypeIsPassive(high) && firrtlTypesAreEquivalent(high, low, false),
                "incompatible mux branches"
            );
        }
        self.expr(parent, "firrtl.mux", &[sel, yes, no], &[])
    }

    #[track_caller]
    pub(super) fn check_connection(dest: Value, src: Value) {
        unsafe {
            const SOURCE: i32 = 1;
            const SINK: i32 = 2;
            const DUPLEX: i32 = 3;
            assert!(
                matches!(firrtlValueFoldFlow(dest, SOURCE), SINK | DUPLEX),
                "connection destination is read-only"
            );
            assert!(
                firrtlTypesAreEquivalent(mlirValueGetType(dest), mlirValueGetType(src), true),
                "connection type mismatch: {:?} <- {:?}",
                type_of(dest),
                type_of(src)
            );
        }
    }

    pub(super) fn connect(&self, parent: Block, dest: Value, src: Value) {
        self.append(
            parent,
            "firrtl.connect",
            &[dest, src],
            &[],
            ResultType::None,
            &[],
        );
    }

    #[track_caller]
    pub(super) fn when(&self, parent: Block, cond: Value) -> (Operation, [Block; 2]) {
        let op = self.append(
            parent,
            "firrtl.when",
            &[cond],
            &[],
            ResultType::None,
            &[Some(&[]), Some(&[])],
        );
        (op, [block(op, 0), block(op, 1)])
    }

    #[track_caller]
    pub(super) fn extend_when(&self, root: Operation) {
        // Rust evaluates chained arguments after the outer when. They must dominate its
        // regions, but moving past a connect or another when changes last-connect priority.
        unsafe {
            let mut last = root;
            loop {
                let next = mlirOperationGetNextInBlock(last);
                if next.0.is_null() {
                    break;
                }
                assert!(
                    mlirOperationGetNumResults(next) > 0,
                    "cannot extend a when chain across another statement"
                );
                last = next;
            }
            if last != root {
                mlirOperationMoveAfter(root, last);
            }
        }
    }

    pub(super) fn verify(&self) -> bool {
        unsafe { mlirOperationVerify(mlirModuleGetOperation(self.root)) }
    }

    fn emit(&self, write: unsafe extern "C" fn(Operation, Callback, *mut c_void)) -> Vec<u8> {
        unsafe extern "C" fn collect(chunk: StringRef, data: *mut c_void) {
            if chunk.length != 0 {
                unsafe {
                    let bytes = std::slice::from_raw_parts(chunk.data.cast::<u8>(), chunk.length);
                    (*data.cast::<Vec<u8>>()).extend_from_slice(bytes);
                }
            }
        }
        let mut bytes = Vec::new();
        unsafe {
            write(
                mlirModuleGetOperation(self.root),
                collect,
                (&raw mut bytes).cast(),
            )
        };
        bytes
    }

    pub(super) fn bytecode(&self) -> Vec<u8> {
        self.emit(mlirOperationWriteBytecode)
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8(self.emit(mlirOperationPrint)).expect("invalid MLIR UTF-8")
    }
}
