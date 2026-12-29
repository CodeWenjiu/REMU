use super::{ALU_STYLES, DIV_STYLES, MUL_STYLES, PC_STEPS, PolicyArgs, Resolution, bpu::bpu_name};
use rtl_core::{CorePolicy, InstructionBuffer, Isa};
use serde_json::{Value, json};

fn style_name<T: Copy + PartialEq, const N: usize>(
    options: [(&'static str, T); N],
    style: T,
) -> &'static str {
    options
        .into_iter()
        .find(|(_, value)| *value == style)
        .expect("parsed style")
        .0
}

fn front_name(buffer: InstructionBuffer) -> String {
    match buffer {
        InstructionBuffer::Coupled => "coupled".to_owned(),
        InstructionBuffer::Registered(depth) => format!("ibuf{depth}"),
        InstructionBuffer::FallThrough(depth) => format!("flow{depth}"),
    }
}

impl PolicyArgs {
    fn overrides(&self) -> Value {
        let mut overrides = json!({
            "pcStep": self.integer.pc_step.map(|v| style_name(PC_STEPS, v)),
            "alu": self.integer.alu.map(|v| style_name(ALU_STYLES, v)),
            "mul": self.integer.mul.map(|v| style_name(MUL_STYLES, v)),
            "div": self.integer.div.map(|v| style_name(DIV_STYLES, v)),
            "bypass": self.bypass, "cqDepth": self.cq_depth, "power": self.power,
            "csrPath": self.csr_path, "mem": self.mem, "fpu": self.fpu,
            "issue": self.issue, "front": self.front, "bpu": self.bpu,
        });
        overrides
            .as_object_mut()
            .unwrap()
            .retain(|_, v| !v.is_null());
        overrides
    }
}

impl Resolution {
    fn adjustments(&self, args: &PolicyArgs, isa: Isa) -> Value {
        let requested = self.requested;
        let implementation = self.effective.implementation;
        let mut changes = json!({});
        if implementation.pc_step != requested.implementation.pc_step {
            changes["pcStep"] = json!("FPGA uses native PC arithmetic by default");
        }
        if requested.frontend.bpu != self.effective.frontend.bpu {
            changes["bpu"] = if self.effective.frontend.bpu.is_none() {
                json!("Compressed presets use sequential fetch unless --bpu is explicit")
            } else {
                json!("FPGA uses registers for BTBs with up to four targets")
            };
        }
        if implementation.alu != requested.implementation.alu {
            changes["alu"] = json!("FPGA uses the carry chain");
        }
        if isa.has_m && implementation.mul != requested.implementation.mul {
            changes["mul"] = json!("FPGA maps balanced multipliers to DSPs");
        }
        if self.effective.memory != requested.memory {
            changes["mem"] =
                json!("FPGA stores load metadata in the completion queue without a store buffer");
        }
        if !isa.has_f && args.fpu.is_some() {
            changes["fpu"] = json!("F is disabled");
        }
        if self.effective.backend.cq_depth == 0 {
            if args.csr_path.is_some() {
                changes["csrPath"] =
                    json!("CSR queue storage is absent without a completion queue");
            }
            if !self.effective.memory.format_in_lsu {
                changes["mem"] = json!("Blocking loads are formatted in the LSU");
            }
        }
        changes
    }

    pub(crate) fn report(&self, args: &PolicyArgs, isa: Isa, resolved: &mut Value) {
        let CorePolicy {
            frontend,
            backend,
            memory,
            implementation,
        } = self.effective;
        let fpu = if implementation.pipelined_fpu {
            "pipelined"
        } else {
            "serial"
        };
        let mut effective = json!({
            "pcStep": style_name(PC_STEPS, implementation.pc_step),
            "alu": format!("{:?}", implementation.alu),
            "mul": isa.has_m.then(|| format!("{:?}", implementation.mul)),
            "div": isa.has_m.then(|| format!("{:?}", implementation.div)),
            "bypass": format!("{:?}", backend.bypass),
            "cqDepth": backend.cq_depth,
            "power": if implementation.operand_isolation { "isolate" } else { "none" },
            "csrPath": if backend.per_entry_csr { "per-entry" } else { "sideband" },
            "mem": format!("sb{}:{}", memory.store_buffer_depth, if memory.format_in_lsu { "lsu" } else { "cq" }),
            "fpu": isa.has_f.then_some(fpu),
            "issue": "single",
            "front": front_name(frontend.buffer),
            "bpu": frontend.bpu.map(bpu_name),
        });
        resolved
            .as_object_mut()
            .unwrap()
            .extend(effective.as_object().unwrap().clone());
        resolved["profile"] = json!(args.profile_name());
        resolved["lsqDepth"] = json!(backend.cq_depth);
        resolved["fpu"] = json!(fpu);
        if self.requested.frontend.bpu == frontend.bpu
            && frontend.bpu.is_some()
            && let Some(token) = &args.bpu
        {
            resolved["bpu"] = json!(token);
        }
        if backend.cq_depth == 0 {
            effective["csrPath"] = Value::Null;
            effective["mem"] = json!("sb0:lsu");
        }
        resolved["requested"] =
            json!({"profile": args.profile_name(), "overrides": args.overrides()});
        resolved["effective"] = effective;
        resolved["adjustments"] = self.adjustments(args, isa);
    }
}
