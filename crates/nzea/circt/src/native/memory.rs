use super::{Module, ResultType};
use crate::{Field, Type as DataType, sys::*};

impl Module {
    #[track_caller]
    pub(crate) fn memory(
        &self,
        parent: Block,
        name: &str,
        depth: u32,
        data: DataType,
        mask: DataType,
        synchronous: bool,
    ) -> [Value; 2] {
        let addr_width = (u32::BITS - (depth - 1).leading_zeros()).max(1);
        let mut writer = vec![
            Field::aligned("addr", DataType::UInt(addr_width)),
            Field::aligned("en", DataType::Bool),
            Field::aligned("clk", DataType::Clock),
        ];
        let mut reader = writer.clone();
        reader.push(Field::flipped("data", data.clone()));
        writer.push(Field::aligned("data", data));
        writer.push(Field::aligned("mask", mask));
        let ports = [
            self.ty(&DataType::Bundle(reader)),
            self.ty(&DataType::Bundle(writer)),
        ];
        let integer = |width, value| unsafe {
            mlirIntegerAttrGet(mlirIntegerTypeGet(self.context, width), value)
        };
        const RUW_UNDEFINED: i32 = 0;
        let empty = self.array(&[]);
        let attrs = [
            ("name", self.string(name)),
            ("nameKind", self.interesting_name()),
            ("depth", integer(64, depth.into())),
            ("readLatency", integer(32, synchronous.into())),
            ("writeLatency", integer(32, 1)),
            ("ruw", unsafe {
                firrtlAttrGetRUW(self.context, RUW_UNDEFINED)
            }),
            (
                "portNames",
                self.array(&[self.string("r"), self.string("w")]),
            ),
            ("annotations", empty),
            ("portAnnotations", self.array(&[empty, empty])),
        ];
        let op = self.append(
            parent,
            "firrtl.mem",
            &[],
            &attrs,
            ResultType::Explicit(&ports),
            &[],
        );
        unsafe { [mlirOperationGetResult(op, 0), mlirOperationGetResult(op, 1)] }
    }
}
