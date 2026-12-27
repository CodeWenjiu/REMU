use std::collections::HashSet;
use std::ptr::null_mut;

use super::{DataType, Module};
use crate::{Field, sys::*};

impl Module {
    pub(super) fn ty(&self, ty: &DataType) -> Type {
        let ctx = self.context;
        unsafe {
            match ty {
                DataType::UInt(w) => {
                    firrtlTypeGetUInt(ctx, (*w).try_into().expect("FIRRTL width exceeds i32"))
                }
                DataType::SInt(w) => {
                    firrtlTypeGetSInt(ctx, (*w).try_into().expect("FIRRTL width exceeds i32"))
                }
                DataType::Bool => firrtlTypeGetUInt(ctx, 1),
                DataType::Clock => firrtlTypeGetClock(ctx),
                DataType::Reset => firrtlTypeGetReset(ctx),
                DataType::AsyncReset => firrtlTypeGetAsyncReset(ctx),
                DataType::Vector(element, count) => {
                    firrtlTypeGetVector(ctx, self.ty(element), *count as usize)
                }
                DataType::Bundle(fields) => {
                    let mut names = HashSet::new();
                    let fields: Vec<_> = fields
                        .iter()
                        .map(|field| {
                            assert!(
                                names.insert(&field.name),
                                "duplicate bundle field {}",
                                field.name
                            );
                            BundleField {
                                name: mlirIdentifierGet(ctx, field.name.as_str().into()),
                                flip: field.flip,
                                ty: self.ty(&field.ty),
                            }
                        })
                        .collect();
                    firrtlTypeGetBundle(ctx, fields.len(), fields.as_ptr())
                }
            }
        }
    }
}

fn field(ty: Type, index: usize) -> BundleField {
    let mut field = BundleField {
        name: Identifier(null_mut()),
        flip: false,
        ty: Type(null_mut()),
    };
    unsafe { firrtlTypeGetBundleFieldByIndex(ty, index, &mut field) };
    assert!(
        !field.name.0.is_null() && !field.ty.0.is_null(),
        "invalid bundle field {index}"
    );
    field
}

fn name(field: &BundleField) -> &str {
    unsafe {
        let s = mlirIdentifierStr(field.name);
        let bytes = std::slice::from_raw_parts(s.data.cast::<u8>(), s.length);
        std::str::from_utf8(bytes).expect("invalid MLIR identifier")
    }
}

pub(crate) fn field_index(value: Value, key: &str) -> u32 {
    unsafe {
        let ty = mlirValueGetType(value);
        assert!(firrtlTypeIsABundle(ty), "field access requires a bundle");
        (0..firrtlTypeGetBundleNumFields(ty))
            .find(|&i| name(&field(ty, i)) == key)
            .unwrap_or_else(|| panic!("unknown field {key}")) as u32
    }
}

pub(crate) fn vector_len(value: Value) -> usize {
    unsafe {
        let ty = mlirValueGetType(value);
        assert!(firrtlTypeIsAVector(ty), "indexing requires a vector");
        firrtlTypeGetVectorNumElements(ty)
    }
}

pub(crate) fn type_of(value: Value) -> DataType {
    describe(unsafe { mlirValueGetType(value) })
}

fn describe(ty: Type) -> DataType {
    unsafe {
        if firrtlTypeIsAUInt(ty) || firrtlTypeIsASInt(ty) {
            let width =
                u32::try_from(firrtlTypeGetBitWidth(ty, false)).expect("unknown FIRRTL width");
            if firrtlTypeIsASInt(ty) {
                DataType::SInt(width)
            } else {
                DataType::UInt(width)
            }
        } else if firrtlTypeIsAClock(ty) {
            DataType::Clock
        } else if firrtlTypeIsAAsyncReset(ty) {
            DataType::AsyncReset
        } else if firrtlTypeIsAReset(ty) {
            DataType::Reset
        } else if firrtlTypeIsAVector(ty) {
            describe(firrtlTypeGetVectorElement(ty))
                .vector(firrtlTypeGetVectorNumElements(ty) as u32)
        } else {
            assert!(firrtlTypeIsABundle(ty), "unsupported FIRRTL type");
            DataType::Bundle(
                (0..firrtlTypeGetBundleNumFields(ty))
                    .map(|i| {
                        let f = field(ty, i);
                        Field {
                            name: name(&f).to_owned(),
                            flip: f.flip,
                            ty: describe(f.ty),
                        }
                    })
                    .collect(),
            )
        }
    }
}
