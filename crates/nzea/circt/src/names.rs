use std::{collections::HashSet, sync::LazyLock};

use crate::{Circuit, Domain, Type, Value, native::Module};

#[must_use = "keep the guard alive for the duration of the naming scope"]
pub struct NameScope<'a> {
    circuit: &'a Circuit,
    slot: usize,
}

impl Drop for NameScope<'_> {
    fn drop(&mut self) {
        let mut scopes = self.circuit.name_scopes.borrow_mut();
        scopes[self.slot] = None;
        while matches!(scopes.last(), Some(None)) {
            scopes.pop();
        }
    }
}

fn unique(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    assert!(!stem.is_empty(), "name must not be empty");
    if !taken(stem) {
        return stem.to_owned();
    }
    (1_usize..)
        .map(|suffix| format!("{stem}_{suffix}"))
        .find(|candidate| !taken(candidate))
        .unwrap()
}

fn bundle_leaves(prefix: &str, ty: &Type, leaves: &mut Vec<String>) {
    if let Type::Bundle(fields) = ty {
        for field in fields {
            let name = format!("{prefix}_{}", field.name);
            if matches!(field.ty, Type::Bundle(_)) {
                bundle_leaves(&name, &field.ty, leaves);
            } else {
                leaves.push(name);
            }
        }
    }
}

impl Circuit {
    pub(super) fn reserve_declaration(&self, name: &str) {
        self.declarations.borrow_mut().insert(name.to_owned());
    }

    #[track_caller]
    pub(super) fn reserve_signal(&self, name: &str, ty: &Type) {
        assert!(!name.is_empty(), "declaration name must not be empty");
        let mut leaves = Vec::new();
        bundle_leaves(name, ty, &mut leaves);
        let mut declarations = self.declarations.borrow_mut();
        assert!(
            !declarations.contains(name) && !leaves.iter().any(|leaf| declarations.contains(leaf)),
            "duplicate declaration {name} in {}",
            self.interface.name
        );
        declarations.insert(name.to_owned());
        declarations.extend(leaves);
    }

    #[track_caller]
    pub fn name_scope(&self, prefix: &str) -> NameScope<'_> {
        assert!(!prefix.is_empty(), "name prefix must not be empty");
        let mut scopes = self.name_scopes.borrow_mut();
        let slot = scopes.len();
        scopes.push(Some(prefix.to_owned()));
        NameScope {
            circuit: self,
            slot,
        }
    }

    #[track_caller]
    pub fn with_name_scope<T>(&self, prefix: &str, body: impl FnOnce() -> T) -> T {
        let _scope = self.name_scope(prefix);
        body()
    }

    #[track_caller]
    #[must_use = "keep the guard alive for the duration of the naming scope"]
    pub fn name_scope_for<'a>(&self, signal: impl Into<Value<'a>>) -> Option<NameScope<'_>> {
        let signal = signal.into();
        self.check(signal);
        self.interface
            .root_name(signal.raw)
            .map(|name| self.name_scope(name))
    }

    pub fn unique_signal_name(&self, stem: &str) -> String {
        self.unique_local_name(&self.scoped_stem(stem), None)
    }

    pub fn unique_typed_name(&self, stem: &str, ty: &Type) -> String {
        self.unique_local_name(&self.scoped_stem(stem), Some(ty))
    }

    fn scoped_stem(&self, stem: &str) -> String {
        let mut name = String::new();
        for prefix in self.name_scopes.borrow().iter().flatten() {
            name.push_str(prefix);
            name.push('_');
        }
        name.push_str(stem);
        name
    }

    pub fn unique_instance_name(&self, stem: &str) -> String {
        self.unique_local_name(stem, None)
    }

    fn unique_local_name(&self, stem: &str, ty: Option<&Type>) -> String {
        let declarations = self.declarations.borrow();
        unique(stem, |name| {
            if reserved(name) || declarations.contains(name) {
                return true;
            }
            let mut leaves = Vec::new();
            if let Some(ty) = ty {
                bundle_leaves(name, ty, &mut leaves);
            }
            leaves
                .iter()
                .any(|leaf| reserved(leaf) || declarations.contains(leaf))
        })
    }
}

impl<'a> Value<'a> {
    #[track_caller]
    pub fn root_name(self) -> Option<&'a str> {
        self.circuit().interface.root_name(self.raw)
    }
}

impl Domain<'_> {
    pub fn unique_signal_name(self, stem: &str) -> String {
        self.circuit.unique_signal_name(stem)
    }

    pub fn unique_typed_name(self, stem: &str, ty: &Type) -> String {
        self.circuit.unique_typed_name(stem, ty)
    }
}

fn reserved(name: &str) -> bool {
    const KEYWORDS: &str = "
        accept_on alias always always_comb always_ff always_latch and assert assign assume automatic
        before begin bind bins binsof bit break buf bufif0 bufif1 byte case casex casez cell chandle
        checker class clocking cmos config const constraint context continue cover covergroup coverpoint
        cross deassign default defparam design disable dist do edge else end endcase endchecker endclass
        endclocking endconfig endfunction endgenerate endgroup endinterface endmodule endpackage
        endprimitive endprogram endproperty endspecify endsequence endtable endtask enum event eventually
        expect export extends extern final first_match for force foreach forever fork forkjoin function
        generate genvar global highz0 highz1 if iff ifnone ignore_bins illegal_bins implements implies
        import incdir include initial inout input inside instance int integer interconnect interface
        intersect join join_any join_none large let liblist library local localparam logic longint
        macromodule matches medium modport module nand negedge nettype new nexttime nmos nor noshowcancelled
        not notif0 notif1 null or output package packed parameter pmos posedge primitive priority program
        property protected pull0 pull1 pulldown pullup pulsestyle_ondetect pulsestyle_onevent pure
        rand randc randcase randsequence rcmos real realtime ref reg reject_on release repeat restrict
        return rnmos rpmos rtran rtranif0 rtranif1 s_always s_eventually s_nexttime s_until s_until_with
        scalared sequence shortint shortreal showcancelled signed small soft solve specify specparam static
        string strong strong0 strong1 struct super supply0 supply1 sync_accept_on sync_reject_on table
        tagged task this throughout time timeprecision timeunit tran tranif0 tranif1 tri tri0 tri1 triand
        trior trireg type typedef union unique unique0 unsigned until until_with untyped use uwire var
        vectored virtual void wait wait_order wand weak weak0 weak1 while wildcard wire with within wor
        xnor xor";
    static RESERVED: LazyLock<HashSet<&str>> =
        LazyLock::new(|| KEYWORDS.split_ascii_whitespace().collect());
    RESERVED.contains(name)
}

impl Module {
    pub(super) fn unique_definition_name(&self, stem: &str) -> String {
        let trace = self.trace.borrow();
        unique(stem, |name| trace.modules.contains_key(name))
    }
}
