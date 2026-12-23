package nzea_core

import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.{DivOp, ExecPolicy, IntOp, MulOp}
import nzea_core.back.CorePlan
import nzea_core.back.mem.{DbusUser, LsuOp, MemOp, MemPolicy}
import nzea_core.config.{BpuConfig, BpuStrategy, BypassLevel, CsrPath, IssuePolicy, PowerPolicy, Predecode, RasConfig}
import nzea_core.front.FrontPolicy
import nzea_core.front.ifu.IbusUser
import nzea_core.isa.{Backend, Isa}
import nzea_rtl.{DumpRegistry, Elaborate, Lowering, RtlFlow}
import nzea_rtl.stat.StatScope
import utest.*

// zaozi caches elaborated parameters for the lifetime of a JVM, but withLinked removes their MLIR files.
object CoreSimDesign:

    def main(args: Array[String]): Unit =
        val p = upickle.default.read[CoreParameter](os.read(os.pwd / "parameter.json"))
        Elaborate.withLinked(
            Core.moduleName(p),
            os.pwd,
            cfg => os.write(cfg, upickle.default.write(p)),
            cfg => Core.main(Array("design", cfg.toString))
        )(Elaborate.verilogInto(_, os.pwd, Lowering.of(p.flow)))
        DumpRegistry.emitAll(os.pwd)

object CoreSimTest extends TestSuite:
    private val root = os.Path(sys.env("MILL_WORKSPACE_ROOT"))
    private val testDir = root / "nzea_core" / "test"

    private def program(name: String, isa: Isa, dir: os.Path): Int =
        os.proc("nu", "-n", testDir / "asm" / "build-elf.nu", name, isa.name, dir).call(cwd = root)
        val elf = dir / s"$name-${isa.name}.elf"
        val binary = dir / s"$name.bin"
        os.proc("llvm-objcopy", "-O", "binary", "--only-section=.text", elf, binary).call()
        val words = os.read.bytes(binary).grouped(4).map(_.reverse.map(b => f"$b%02x").mkString).toVector
        if name == "issue_order" then
            val code = words.map(w => java.lang.Integer.parseUnsignedInt(w, 16))
            val mulDiv = code.filter(i => (i & 0xfe00007f) == 0x02000033)
            assert(code.forall(i => (i & 3) == 3))
            assert(mulDiv.size == (if isa.hasM then 4 else 0))
            assert(code.exists(i => (i & 0x7f) == 0x3b) == (isa.xlen.bits == 64))
        os.write(dir / s"$name.hex", words.mkString("\n") + "\n")
        words.size

    private def simulate(p: CoreParameter, words: Int, dir: os.Path): Unit =
        os.write(dir / "parameter.json", upickle.default.write(p))
        val java = os.Path(sys.props("java.home")) / "bin" / "java"
        os.proc(
            java,
            "--enable-native-access=ALL-UNNAMED",
            s"-Djava.library.path=${sys.props("java.library.path")}",
            "-cp",
            sys.props("nzea.core.testClasspath"),
            "nzea_core.CoreSimDesign"
        ).call(cwd = dir, timeout = 30000)
        val files = os.read.lines(dir / "filelist.f")
        assert(files.contains("FpIssue.sv") == p.isa.hasF)
        assert(os.read(dir / "Core.sv").contains("fp_trace_valid") == p.isa.hasF)
        assert(files.contains("Mul.sv") == p.isa.hasM, files.contains("Div.sv") == p.isa.hasM)
        assert(files.contains("CompletionQueue.sv") == (p.lsqDepth != 0), files.contains("Btb.sv") == p.bpu.isDefined)
        val rasDepth = p.bpu.flatMap(_.ras).fold(0)(_.depth)
        assert(files.contains("Ras.sv") == (rasDepth > 0))
        val width = p.config.width
        val mode = p.bpu.fold(Predecode.Off)(_.policy.predecode)
        val args = Seq(
            "iverilog",
            "-g2012",
            "-s",
            "tb",
            "-o",
            "tb.vvp",
            "-f",
            "filelist.f",
            s"-Ptb.XLEN=$width",
            s"-Ptb.IU=${IbusUser.userWidth(width)}",
            s"-Ptb.DU=${DbusUser.userWidth}",
            s"-Ptb.HAS_M=${if p.isa.hasM then 1 else 0}",
            s"-Ptb.WORDS=$words",
            s"-Ptb.RAS_DEPTH=$rasDepth",
            s"-Ptb.EARLY_JAL=${if mode.jal then 1 else 0}",
            s"-Ptb.EXECUTE=${if p.bypass.execute then 1 else 0}",
            s"-Ptb.QUEUED=${if p.lsqDepth == 4 then 1 else 0}",
            (testDir / "issue_order.sv").toString
        )
        os.proc(args).call(cwd = dir)
        val run = os.proc("vvp", "tb.vvp").call(cwd = dir, timeout = 10000)
        val config = s"${p.isa} depth=${p.lsqDepth} bypass=${p.bypass} bpu=${p.bpu.map(_.name).getOrElse("off")}"
        println(s"$config: ${run.out.text().trim}")
        assert(run.out.text().contains("ISSUE_ORDER PASS"))
        val smallBtb = p.lsqDepth == 4 && p.bpu.exists(_.strategy == BpuStrategy.Bimodal(64, 4))
        p.bpu.filter(_.policy.ahead).foreach { config =>
            val sets = config.strategy.targets / config.policy.ways
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "ahead_order",
                "-o",
                "ahead.vvp",
                "-f",
                "filelist.f",
                s"-Pahead_order.XLEN=$width",
                s"-Pahead_order.SET_BITS=${Integer.numberOfTrailingZeros(sets)}",
                testDir / "ahead_order.sv"
            ).call(cwd = dir)
            val run = os.proc("vvp", "ahead.vvp").call(cwd = dir, timeout = 10000)
            assert(run.out.text().contains("AHEAD_ORDER PASS"))
        }
        p.bpu.filter(c => c.policy.ways > 1 && !c.policy.ahead).foreach { config =>
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "ways_order",
                "-o",
                "ways.vvp",
                "-f",
                "filelist.f",
                s"-Pways_order.XLEN=$width",
                s"-Pways_order.PIPE=${if config.policy.pipedFill then 1 else 0}",
                testDir / "ways_order.sv"
            ).call(cwd = dir)
            val run = os.proc("vvp", "ways.vvp").call(cwd = dir, timeout = 10000)
            assert(run.out.text().contains("WAYS_ORDER PASS"))
        }
        if p.bpu.exists(_.policy.staged) then
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "staged_order",
                "-o",
                "staged.vvp",
                "-f",
                "filelist.f",
                s"-Pstaged_order.XLEN=$width",
                s"-Pstaged_order.EARLY=${if p.bpu.exists(_.policy.earlyRestart) then 1 else 0}",
                testDir / "staged_order.sv"
            ).call(cwd = dir)
            val run = os.proc("vvp", "staged.vvp").call(cwd = dir, timeout = 10000)
            assert(run.out.text().contains("STAGED_ORDER PASS"))
        p.bpu.filter(c => c.strategy.historyBits > 0 && !c.policy.speculative && !c.policy.staged).foreach { config =>
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "direction_order",
                "-o",
                "direction.vvp",
                "-f",
                "filelist.f",
                s"-Pdirection_order.XLEN=$width",
                s"-Pdirection_order.PIPE=${if config.policy.pipelined then 1 else 0}",
                s"-Pdirection_order.TAGGED=${if config.strategy.isInstanceOf[BpuStrategy.Tage] then 1 else 0}",
                testDir / "direction_order.sv"
            ).call(cwd = dir)
            val run = os.proc("vvp", "direction.vvp").call(cwd = dir, timeout = 10000)
            assert(run.out.text().contains("DIRECTION_ORDER PASS"))
        }
        if smallBtb then
            val bench = if rasDepth > 0 then "return_order" else "btb_order"
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                bench,
                "-o",
                "btb.vvp",
                "-f",
                "filelist.f",
                s"-P$bench.XLEN=$width",
                testDir / s"$bench.sv"
            ).call(cwd = dir)
            val btb = os.proc("vvp", "btb.vvp").call(cwd = dir, timeout = 10000)
            assert(btb.out.text().contains(s"${bench.toUpperCase} PASS"))
        if mode != Predecode.Off then
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "jump_order",
                "-o",
                "jump.vvp",
                "-f",
                "filelist.f",
                s"-Pjump_order.XLEN=$width",
                s"-Pjump_order.JAL=${if mode.jal then 1 else 0}",
                s"-Pjump_order.PAIR=${if mode.pair then 1 else 0}",
                testDir / "jump_order.sv"
            ).call(cwd = dir)
            val jumps = os.proc("vvp", "jump.vvp").call(cwd = dir, timeout = 10000)
            assert(jumps.out.text().contains("JUMP_ORDER PASS"))
        if rasDepth > 0 then
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "ras_order",
                "-o",
                "stack.vvp",
                "-f",
                "filelist.f",
                s"-Pras_order.XLEN=$width",
                s"-Pras_order.DEPTH=$rasDepth",
                testDir / "ras_order.sv"
            ).call(cwd = dir)
            val stack = os.proc("vvp", "stack.vvp").call(cwd = dir, timeout = 10000)
            assert(stack.out.text().contains("RAS_ORDER PASS"))
            val hints = os.proc("vvp", "tb.vvp", "+hints").call(cwd = dir, timeout = 10000)
            assert(hints.out.text().contains("RAS_HINTS PASS"))
        if smallBtb || p.bpu.exists(_.strategy == BpuStrategy.Bimodal(64, 16)) then
            val calls = os.proc("vvp", "tb.vvp", "+calls").call(cwd = dir, timeout = 10000).out.text()
            println(s"$config: ${calls.trim}")
            assert(calls.contains("RAS_CALLS PASS"))
            if rasDepth >= 2 then assert(calls.contains("misses=2 "))
            if rasDepth == 0 then assert(calls.contains("misses=10 "))
        val branch = os.proc("vvp", "tb.vvp", "+branch").call(cwd = dir, timeout = 10000)
        assert(branch.out.text().contains("BRANCH_RECOVERY PASS"))
        if p.lsqDepth == 4 then
            val priority = os.proc("vvp", "tb.vvp", "+priority").call(cwd = dir, timeout = 10000)
            assert(priority.out.text().contains("BRANCH_IRQ PASS"))
        val fence = os.proc("vvp", "tb.vvp", "+fence").call(cwd = dir, timeout = 10000)
        assert(fence.out.text().contains("FENCE_ORDER PASS"))
        for flags <- Seq(Seq("+mem"), Seq("+mem", "+ack")) do
            val memory = os.proc("vvp", "tb.vvp", flags).call(cwd = dir, timeout = 10000)
            assert(memory.out.text().contains("MEM_ORDER PASS"))
        if p.lsqDepth > 0 && p.bypass == BypassLevel.Execute && p.bpu.nonEmpty then
            val plan = CorePlan(p.config)
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "queue_order",
                "-o",
                "queue.vvp",
                "-f",
                "filelist.f",
                s"-Pqueue_order.XLEN=$width",
                s"-Pqueue_order.DEPTH=${p.lsqDepth}",
                s"-Pqueue_order.DU=${DbusUser.userWidth}",
                s"-Pqueue_order.OP_WIDTH=${plan.params.opWidth}",
                s"-Pqueue_order.MEM=${Backend.MEM.lit}",
                s"-Pqueue_order.LOAD=${plan.memOps.lit(MemOp.Lsu(LsuOp.LW))}",
                Seq(LsuOp.LB, LsuOp.LBU, LsuOp.LH, LsuOp.LHU).map { op =>
                    s"-Pqueue_order.$op=${plan.memOps.lit(MemOp.Lsu(op))}"
                },
                testDir / "queue_order.sv"
            ).call(cwd = dir)
            val queue = os.proc("vvp", "queue.vvp").call(cwd = dir, timeout = 10000)
            assert(queue.out.text().contains("QUEUE_ORDER PASS"))
        if p.isa.hasM && p.lsqDepth == 4 then
            val reset = os.proc("vvp", "tb.vvp", "+reset").call(cwd = dir, timeout = 10000)
            assert(reset.out.text().contains("ISSUE_ORDER PASS"))
            val ops = IntOp.set(p.isa)
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "long_result",
                "-o",
                "long.vvp",
                "-f",
                "filelist.f",
                s"-Plong_result.XLEN=$width",
                s"-Plong_result.OP_WIDTH=${ops.width}",
                s"-Plong_result.MUL_OP=${ops.lit(IntOp.mul)}",
                s"-Plong_result.MULH_OP=${ops.lit(IntOp.Mul(MulOp.Mulh))}",
                s"-Plong_result.DIV_OP=${ops.lit(IntOp.Div(DivOp.Div))}",
                testDir / "long_result.sv"
            ).call(cwd = dir)
            val long = os.proc("vvp", "long.vvp").call(cwd = dir, timeout = 10000)
            assert(long.out.text().contains("LONG_RESULT PASS"))

    private def matrix(isa: Isa): Unit =
        val scratch = os.temp.dir(prefix = "nzea-core-sim")
        try
            val words = program("issue_order", isa, scratch)
            val memoryWords = program("mem_order", isa, scratch)
            val branchWords = program("branch_recovery", isa, scratch)
            val irqWords = program("branch_irq", isa, scratch)
            val fenceWords = program("fence_order", isa, scratch)
            assert(memoryWords == 77, branchWords == 17, irqWords == 15, fenceWords == 38)
            val callsWords = program("ras_calls", isa, scratch)
            val hintsWords = program("ras_hints", isa, scratch)
            assert(callsWords == 22, hintsWords == 14)
            val baseline = Seq(None, Some(BpuConfig(BpuStrategy.Bimodal(64, 4), None)))
            val predictors = Seq(None, Some(RasConfig(8))).map(ras => Some(BpuConfig(BpuStrategy.Bimodal(64, 16), ras)))
            val smallRas = Some(BpuConfig(BpuStrategy.Bimodal(64, 4), Some(RasConfig(2))))
            val extra = Some(BpuConfig(BpuStrategy.Bimodal(64, 16), Some(RasConfig(if isa.hasM then 3 else 1))))
            val regular = for
                depth <- (if isa == Isa("riscv32im") then Seq(0, 4, 2, 8) else Seq(0, 4))
                bypass <- BypassLevel.values
                bpu <- baseline
                if (sys.env.contains("NZEA_FULL_MATRIX") && (depth == 0 || depth == 4)) ||
                    (depth == 0 && bypass == BypassLevel.None && bpu.isEmpty) ||
                    (depth > 0 && bypass == BypassLevel.Execute && bpu.nonEmpty) ||
                    (depth == 4 && bypass == BypassLevel.Commit && bpu.isEmpty)
            yield (depth, bypass, bpu)
            val aheadStorage = if isa.hasM then "+btb:regs" else ""
            val custom = Seq(
                "tage:16:16:3:2:4/1/3,8/2/4+targets:conditional+snapshots:2+train:pipe+lookup:staged+restart:early+ways:4+fill:pipe+index:xor+read:ahead+target:page" + aheadStorage,
                "tage:16:16:3:2:4/1/3,8/2/4+targets:conditional+snapshots:2+train:pipe+lookup:staged+restart:early+btb:regs+ways:4+fill:pipe",
                "bimodal:32:16+ways:4+fill:pipe+targets:conditional" + (if isa.hasM then "+btb:regs" else ""),
                "tage:16:8:3:2:4/1/3,8/2/4+targets:conditional+snapshots:2+train:pipe+lookup:staged+restart:early",
                "gshare:16:8:5+snapshots:2+index:xor",
                "tage:16:8:3:2:4/1/3,8/2/4+targets:conditional+snapshots:2+train:pipe+lookup:staged",
                "tage:16:8:3:2:4/1/3,8/2/4+targets:conditional+snapshots:4",
                "tage:16:8:3:2:4/1/3,8/2/4+targets:conditional+snapshots:4+train:pipe+ways:2",
                "gshare:16:8:5+targets:conditional+snapshots:2+history:spec+ways:2+btb:regs",
                "bimodal:64:4+ras:2+btb:regs+predecode:both",
                if isa.hasM then "bimodal:64:4+ras:2+btb:regs+predecode:pair"
                else "bimodal:32:8+pht:ram+protect:3+ras:3+returns:4+predecode:jal"
            ).map(token => Some(BpuConfig.parseOrThrow(token)))
            val prediction =
                ((predictors :+ smallRas) ++ custom).map((4, BypassLevel.Execute, _)) :+ (0, BypassLevel.Execute, extra)
            for (depth, bypass, bpu) <- regular ++ prediction do
                val dir = scratch / s"$depth-$bypass-${bpu.map(_.name).getOrElse("off")}".replace('/', '_')
                os.makeDir(dir)
                os.copy(scratch / "issue_order.hex", dir / "code.hex")
                os.copy(scratch / "mem_order.hex", dir / "mem.hex")
                os.copy(scratch / "fence_order.hex", dir / "fence.hex")
                os.copy(scratch / "branch_recovery.hex", dir / "branch.hex")
                os.copy(scratch / "branch_irq.hex", dir / "priority.hex")
                os.copy(scratch / "ras_calls.hex", dir / "calls.hex")
                os.copy(scratch / "ras_hints.hex", dir / "hints.hex")
                val p = CoreParameter(
                    isa,
                    0x80000000L,
                    RtlFlow.Yosys,
                    Seq("0x100000:0x1000"),
                    bypass,
                    bpu,
                    depth,
                    StatScope.root,
                    ExecPolicy.baseline,
                    PowerPolicy(operandIsolation = depth == 4 && bypass == BypassLevel.Execute && bpu == baseline.last),
                    CsrPath.PerEntry,
                    MemPolicy.baseline,
                    FpuStyle.Serial,
                    FrontPolicy.baseline,
                    IssuePolicy.Single
                )
                simulate(p, words, dir)
        finally os.remove.all(scratch)

    val tests = Tests:
        test("rv32i")(matrix(Isa("riscv32i")))
        test("rv32im")(matrix(Isa("riscv32im")))
        test("rv64i")(matrix(Isa("riscv64i")))
        test("rv64im")(matrix(Isa("riscv64im")))
