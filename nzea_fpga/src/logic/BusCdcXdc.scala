package nzea_fpga.logic

import nzea_fpga.{Clocks, XdcRegistry}
import nzea_fpga.device.ddr3.Ddr3Clocks
import nzea_rtl.bus.LiteBusCdc

object BusCdcXdc:

    def register(syncStages: Int): Unit = XdcRegistry.onEmit("busCdc")(text(syncStages))

    def text(syncStages: Int): String =
        val names = LiteBusCdc.Names
        val edges = LiteBusCdc.payloadEdges(syncStages)
        val payload = Clocks.independentCore match
            case Some(core) =>
                // UG903: independent clock generators have no defined relative phase. Reserve one receiver period
                // of the toggle synchronizer's latency for setup, jitter and skew.
                val req = (edges - 1) * 1000.0 / Ddr3Clocks.loads.mhz
                val resp = (edges - 1) * 1000.0 / core.mhz
                s"""|set_max_delay $req -datapath_only -from [get_cells -hierarchical {*${names.nearReqPayload}_*reg*}] -to [get_cells -hierarchical {*${names.farReqHeld}_*reg*}]
                    |set_max_delay $resp -datapath_only -from [get_cells -hierarchical {*${names.farRespHeld}_*reg*}] -to [get_cells -hierarchical {*${names.nearRespHeld}_*reg*}]
                    |""".stripMargin
            case None =>
                s"""|set_multicycle_path $edges -setup -end -from [get_cells -hierarchical {*${names.nearReqPayload}_*reg*}] -to [get_cells -hierarchical {*${names.farReqHeld}_*reg*}]
                    |set_multicycle_path ${edges - 1} -hold -end -from [get_cells -hierarchical {*${names.nearReqPayload}_*reg*}] -to [get_cells -hierarchical {*${names.farReqHeld}_*reg*}]
                    |set_multicycle_path $edges -setup -end -from [get_cells -hierarchical {*${names.farRespHeld}_*reg*}] -to [get_cells -hierarchical {*${names.nearRespHeld}_*reg*}]
                    |set_multicycle_path ${edges - 1} -hold -end -from [get_cells -hierarchical {*${names.farRespHeld}_*reg*}] -to [get_cells -hierarchical {*${names.nearRespHeld}_*reg*}]
                    |""".stripMargin
        s"""|# LiteBusCdc holds each payload stable until the receiver sees the synchronized toggle.
            |# Bound the payload delay; only the toggle paths into the synchronizers are false paths.
            |${payload}# The reg* suffix includes replicated toggle registers, not the *_i_* logic driving them.
            |set_property ASYNC_REG TRUE [get_cells -hierarchical {*${names.farReqSync}*_reg* *${names.nearRespSync}*_reg*}]
            |set_false_path -from [get_cells -hierarchical {*${names.nearReqToggle}_reg*}] -to [get_cells -hierarchical {*${names.farReqSync}*}]
            |set_false_path -from [get_cells -hierarchical {*${names.farRespToggle}_reg*}] -to [get_cells -hierarchical {*${names.nearRespSync}*}]
            |""".stripMargin
