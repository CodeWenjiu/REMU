use super::{
    Circuit, Type, Value,
    sys::{Block, Operation},
};

pub struct When<'a> {
    circuit: &'a Circuit,
    parent: Block,
    root: Operation,
    otherwise: Block,
}

#[track_caller]
pub fn when(condition: Value<'_>, body: impl FnOnce()) -> When<'_> {
    condition.circuit.when(condition, body)
}

impl Circuit {
    fn in_block<T>(&self, block: Block, body: impl FnOnce() -> T) -> T {
        struct Restore<'a>(&'a Circuit);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.scopes.borrow_mut().pop();
            }
        }
        self.scopes.borrow_mut().push(block);
        let _restore = Restore(self);
        body()
    }

    #[track_caller]
    pub fn when(&self, condition: Value<'_>, body: impl FnOnce()) -> When<'_> {
        self.check(condition);
        assert_eq!(condition.ty(), Type::UInt(1), "when requires a Bool");
        let parent = self.current();
        let (root, [then_block, otherwise]) = self.module.when(parent, condition.raw);
        self.in_block(then_block, body);
        When {
            circuit: self,
            parent,
            root,
            otherwise,
        }
    }
}

impl When<'_> {
    #[track_caller]
    fn extend(&self) {
        assert!(
            self.circuit.current() == self.parent,
            "when chain escaped its parent block"
        );
        self.circuit.module.extend_when(self.root);
    }

    #[track_caller]
    pub fn elsewhen(self, condition: Value<'_>, body: impl FnOnce()) -> Self {
        self.extend();
        self.circuit.check(condition);
        assert_eq!(condition.ty(), Type::UInt(1), "elsewhen requires a Bool");
        let (_, [then_block, otherwise]) = self.circuit.module.when(self.otherwise, condition.raw);
        self.circuit.in_block(then_block, body);
        Self { otherwise, ..self }
    }

    #[track_caller]
    pub fn otherwise(self, body: impl FnOnce()) {
        self.extend();
        self.circuit.in_block(self.otherwise, body);
    }
}
