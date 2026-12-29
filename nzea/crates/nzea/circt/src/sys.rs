use std::ffi::{c_char, c_void};

macro_rules! handles {
    ($($name:ident),*) => {$(
        #[repr(C)]
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub(super) struct $name(pub(super) *mut c_void);
    )*};
}

handles!(
    Context,
    DialectHandle,
    Dialect,
    Location,
    Module,
    Operation,
    Block,
    Region,
    Value,
    Type,
    Attribute,
    Identifier
);

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct StringRef {
    pub(super) data: *const c_char,
    pub(super) length: usize,
}

impl From<&str> for StringRef {
    fn from(s: &str) -> Self {
        Self {
            data: s.as_ptr().cast(),
            length: s.len(),
        }
    }
}

#[repr(C)]
pub(super) struct NamedAttribute {
    pub(super) name: Identifier,
    pub(super) attribute: Attribute,
}

// Returned by value. Keep the layout in sync with mlir-c/IR.h in the pinned toolchain.
#[repr(C)]
pub(super) struct OperationState {
    name: StringRef,
    location: Location,
    n_results: isize,
    results: *mut Type,
    n_operands: isize,
    operands: *mut Value,
    n_regions: isize,
    regions: *mut Region,
    n_successors: isize,
    successors: *mut Block,
    n_attributes: isize,
    attributes: *mut NamedAttribute,
    infer: bool,
}

#[repr(C)]
pub(super) struct BundleField {
    pub(super) name: Identifier,
    pub(super) flip: bool,
    pub(super) ty: Type,
}

#[repr(C)]
pub(super) enum Direction {
    Input,
    Output,
}

pub(super) type Callback = unsafe extern "C" fn(StringRef, *mut c_void);

unsafe extern "C" {
    pub(super) fn mlirContextCreate() -> Context;
    pub(super) fn mlirContextDestroy(context: Context);
    pub(super) fn mlirGetDialectHandle__firrtl__() -> DialectHandle;
    pub(super) fn mlirGetDialectHandle__sv__() -> DialectHandle;
    pub(super) fn svSVAttributeAttrGet(
        context: Context,
        name: StringRef,
        expression: StringRef,
        emit_as_comment: bool,
    ) -> Attribute;
    pub(super) fn mlirDialectHandleLoadDialect(handle: DialectHandle, context: Context) -> Dialect;
    pub(super) fn mlirLocationFileLineColGet(
        context: Context,
        file: StringRef,
        line: u32,
        column: u32,
    ) -> Location;
    pub(super) fn mlirLocationGetAttribute(location: Location) -> Attribute;
    pub(super) fn mlirModuleCreateEmpty(location: Location) -> Module;
    pub(super) fn mlirModuleDestroy(module: Module);
    pub(super) fn mlirModuleGetBody(module: Module) -> Block;
    pub(super) fn mlirModuleGetOperation(module: Module) -> Operation;
    pub(super) fn mlirIdentifierGet(context: Context, name: StringRef) -> Identifier;
    pub(super) fn mlirArrayAttrGet(
        context: Context,
        count: isize,
        values: *const Attribute,
    ) -> Attribute;
    pub(super) fn mlirArrayAttrGetElement(attr: Attribute, index: isize) -> Attribute;
    pub(super) fn mlirDictionaryAttrGet(
        context: Context,
        count: isize,
        entries: *const NamedAttribute,
    ) -> Attribute;
    pub(super) fn mlirStringAttrGet(context: Context, value: StringRef) -> Attribute;
    pub(super) fn mlirStringAttrGetValue(attr: Attribute) -> StringRef;
    pub(super) fn mlirTypeAttrGet(ty: Type) -> Attribute;
    pub(super) fn mlirFlatSymbolRefAttrGet(context: Context, name: StringRef) -> Attribute;
    pub(super) fn mlirIdentifierStr(name: Identifier) -> StringRef;
    pub(super) fn mlirIntegerAttrGet(ty: Type, value: i64) -> Attribute;
    pub(super) fn mlirIntegerTypeGet(context: Context, width: u32) -> Type;
    pub(super) fn mlirIntegerTypeUnsignedGet(context: Context, width: u32) -> Type;
    pub(super) fn mlirIntegerTypeSignedGet(context: Context, width: u32) -> Type;
    pub(super) fn mlirBlockCreate(
        count: isize,
        types: *const Type,
        locations: *const Location,
    ) -> Block;
    pub(super) fn mlirBlockGetNumArguments(block: Block) -> isize;
    pub(super) fn mlirBlockGetArgument(block: Block, index: isize) -> Value;
    pub(super) fn mlirBlockAppendOwnedOperation(block: Block, op: Operation);
    pub(super) fn mlirRegionCreate() -> Region;
    pub(super) fn mlirRegionAppendOwnedBlock(region: Region, block: Block);
    pub(super) fn mlirOperationStateGet(name: StringRef, location: Location) -> OperationState;
    pub(super) fn mlirOperationStateAddAttributes(
        state: *mut OperationState,
        count: isize,
        attrs: *const NamedAttribute,
    );
    pub(super) fn mlirOperationStateAddResults(
        state: *mut OperationState,
        count: isize,
        types: *const Type,
    );
    pub(super) fn mlirOperationStateAddOperands(
        state: *mut OperationState,
        count: isize,
        operands: *const Value,
    );
    pub(super) fn mlirOperationStateAddOwnedRegions(
        state: *mut OperationState,
        count: isize,
        regions: *const Region,
    );
    pub(super) fn mlirOperationStateEnableResultTypeInference(state: *mut OperationState);
    pub(super) fn mlirOperationCreate(state: *mut OperationState) -> Operation;
    pub(super) fn mlirOperationGetName(op: Operation) -> Identifier;
    pub(super) fn mlirOperationGetAttributeByName(op: Operation, name: StringRef) -> Attribute;
    pub(super) fn mlirOperationGetOperand(op: Operation, index: isize) -> Value;
    pub(super) fn mlirOperationGetResult(op: Operation, index: isize) -> Value;
    pub(super) fn mlirOperationGetRegion(op: Operation, index: isize) -> Region;
    pub(super) fn mlirOperationGetNextInBlock(op: Operation) -> Operation;
    pub(super) fn mlirOperationGetNumResults(op: Operation) -> isize;
    pub(super) fn mlirOperationMoveAfter(op: Operation, other: Operation);
    pub(super) fn mlirRegionGetFirstBlock(region: Region) -> Block;
    pub(super) fn mlirOperationVerify(op: Operation) -> bool;
    pub(super) fn mlirOperationWriteBytecode(op: Operation, callback: Callback, data: *mut c_void);
    pub(super) fn mlirOperationPrint(op: Operation, callback: Callback, data: *mut c_void);
    pub(super) fn mlirValueGetType(value: Value) -> Type;
    pub(super) fn mlirValueIsABlockArgument(value: Value) -> bool;
    pub(super) fn mlirBlockArgumentGetArgNumber(value: Value) -> isize;
    pub(super) fn mlirOpResultGetOwner(value: Value) -> Operation;
    pub(super) fn mlirOpResultGetResultNumber(value: Value) -> isize;
    pub(super) fn firrtlTypeGetVector(context: Context, element: Type, count: usize) -> Type;
    pub(super) fn firrtlTypeGetBundle(
        context: Context,
        count: usize,
        fields: *const BundleField,
    ) -> Type;
    pub(super) fn firrtlTypeIsAVector(ty: Type) -> bool;
    pub(super) fn firrtlTypeIsPassive(ty: Type) -> bool;
    pub(super) fn firrtlAttrGetIntegerFromString(
        ty: Type,
        bits: u32,
        text: StringRef,
        radix: u8,
    ) -> Attribute;
    pub(super) fn firrtlTypeIsABundle(ty: Type) -> bool;
    pub(super) fn firrtlTypeGetVectorNumElements(ty: Type) -> usize;
    pub(super) fn firrtlTypeGetVectorElement(ty: Type) -> Type;
    pub(super) fn firrtlTypeGetBundleNumFields(ty: Type) -> usize;
    pub(super) fn firrtlTypeGetBundleFieldByIndex(
        ty: Type,
        index: usize,
        result: *mut BundleField,
    ) -> bool;
    pub(super) fn firrtlTypesAreEquivalent(dest: Type, src: Type, same_widths: bool) -> bool;
    pub(super) fn firrtlValueFoldFlow(value: Value, flow: std::ffi::c_int) -> std::ffi::c_int;
    pub(super) fn firrtlTypeGetUInt(context: Context, width: i32) -> Type;
    pub(super) fn firrtlTypeGetSInt(context: Context, width: i32) -> Type;
    pub(super) fn firrtlTypeGetClock(context: Context) -> Type;
    pub(super) fn firrtlTypeGetReset(context: Context) -> Type;
    pub(super) fn firrtlTypeGetAsyncReset(context: Context) -> Type;
    pub(super) fn firrtlTypeGetConstType(ty: Type, is_const: bool) -> Type;
    pub(super) fn firrtlTypeIsASInt(ty: Type) -> bool;
    pub(super) fn firrtlTypeIsAUInt(ty: Type) -> bool;
    pub(super) fn firrtlTypeIsAClock(ty: Type) -> bool;
    pub(super) fn firrtlTypeIsAReset(ty: Type) -> bool;
    pub(super) fn firrtlTypeIsAAsyncReset(ty: Type) -> bool;
    pub(super) fn firrtlAttrGetNameKind(context: Context, kind: std::ffi::c_int) -> Attribute;
    pub(super) fn firrtlAttrGetParamDecl(
        context: Context,
        name: Identifier,
        ty: Type,
        value: Attribute,
    ) -> Attribute;
    pub(super) fn firrtlAttrGetRUW(context: Context, behavior: std::ffi::c_int) -> Attribute;
    pub(super) fn firrtlTypeGetBitWidth(ty: Type, ignore_flip: bool) -> i64;
    pub(super) fn firrtlAttrGetConvention(
        context: Context,
        convention: std::ffi::c_int,
    ) -> Attribute;
    pub(super) fn firrtlAttrGetPortDirs(
        context: Context,
        count: usize,
        dirs: *const Direction,
    ) -> Attribute;
}
