# Core implementation and next steps

The design direction and acceptance gates are in [the control-core roadmap](../doc/roadmap.md). This file tracks the working implementation. The September measurements below describe an earlier design, not the current RTL.

## Ahead BTB reads and compressed targets

The [BPU](../nzea_core/src/front/ifu/bp/Bpu.scala) can select a BTB set from the current PC, fall-through, predicted target or return stack before the final redirect decision. The [BTB](../nzea_core/src/front/ifu/bp/Btb.scala) checks the selected set and full tag against the actual PC. A correction that changes the set causes a miss. The [IFU](../nzea_core/src/front/ifu/Ifu.scala) saves fast and staged prediction disagreement so a correction can select its destination independently of the late direction result.

Conditional targets use 12 bits in page mode. Eleven bits select the word in an 8 KiB region and one bit records a crossing. A branch reaches at most half a region, so PC bit 12 identifies the adjacent region on a crossing, including address wraparound. When both XOR index fields fit in the offset, ahead reads store the target set in place of the low word bits and recover them by XOR on lookup.

All four RV32IM runs use the same four TAGE banks, 64 base counters, eight snapshots, speculative history, both jump predecoders and a 32-entry four-way XOR-indexed RAM BTB. The reference was regenerated with both options off. The earlier wram run used different generated RTL. Frequencies are pre-layout iEDA estimates for the mapped Core. The second frequency column includes 350 ps instruction response input delay. Times use the first frequency column.

| Control profile | Read | Target | MHz | MHz with 350 ps | Cell area | IPC | Cycles | Estimated µs | Report directory suffix |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| earlytage | next | full | 841.9 | 767.3 | 106,353 | 0.787 | 54,538 | 64.78 | wram-final |
| cpage | next | page | 827.0 | 778.5 | 100,925 | 0.787 | 54,538 | 65.94 | cpage23 |
| ahead | ahead | full | 1,003.8 | 979.6 | 109,756 | 0.782 | 54,866 | 54.66 | ahead14 |
| apage | ahead | page | 992.8 | 977.3 | 104,708 | 0.782 | 54,866 | 55.27 | apage23 |

Ahead reads raised fetch corrections from 2,131 to 2,295 and added 328 cycles. Compression preserved the cycle counts and saved 4.60% of mapped Core area with ahead reads. The full target configuration exceeded 1 GHz. The compressed configuration met the 105,000 area and 55.4 µs limits but fell short of 1 GHz. Its longest path runs from the instruction response buffer occupancy to the registered lookup PC. The default remains unchanged.

All four runs matched 56 reference words and 42,925 retired instructions. Both ahead runs also matched under intermittent fetch backpressure and passed 50,001 randomized BTB cycles each. The Core suite passed 91 tests across 74 integer configurations, including [set mismatches, collisions and wraparound](../crates/nzea/core/tests/core/ahead_order.sv). Run the [control profiles](../crates/nzea/core/tests/control/check.nu) and reproduce the compressed ahead measurement in the development shell with the following commands.

```bash
just test nzea_core
CONTROL_DIRECTION=1 just test-control
export CLK_FREQ_MHZ=1000
d=build/control/rtl-apage
nu synth/flow/synth.nu "$d" "$d/synth"
nu synth/flow/sta.nu "$d/synth"
```

The recorded reports are under `build/control/rtl-<suffix>/` in `synth/NzeaCore.rpt`, `io350/NzeaCore.rpt` and `synth/synth_stat.txt`. Each `io350/input.sdc` contains the added input delays. The control script names fresh RTL directories after the profile.

## Early restart timing

The [IFU](../nzea_core/src/front/ifu/Ifu.scala) records the fast direction alongside staged TAGE evidence. It compares the saved prediction and fall-through in parallel with the tagged lookup. During a stalled correction the PC can move to the target while requests remain suppressed. Only acceptance advances the epoch and discards younger snapshots. A backend redirect still wins. Speculative history for the tagged lookup uses registered branch enables. The [register BTB](../nzea_core/src/front/ifu/bp/Btb.scala) compares sets in parallel for early restart and retains the old tag on replacement. [Pipelined training](../nzea_core/src/front/ifu/bp/Direction.scala) registers writes after allocation and forwards them to both read ports.

The [control profiles](../crates/nzea/core/tests/control/check.nu) use the same 42,925 retired instructions on RV32IM. Times divide simulated cycles by each pre-layout STA frequency in MHz. Area covers the whole mapped Core. The earlier results below this section describe the preceding implementation.

| Profile | Configuration | MHz | Cell area | IPC | Cycles | Estimated µs |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| wbim | mid4, Bimodal, registered restart | 1,024.7 | 78,263 | 0.734 | 58,476 | 57.07 |
| midtage (prior) | 16 targets, two banks, registered restart | 1,006.4 | 86,430 | 0.729 | 58,887 | 58.52 |
| wreg | Same midtage configuration after changes | 981.1 | 83,065 | 0.729 | 58,887 | 60.02 |
| v16 | 16 targets, two banks, early restart | 1,023.3 | 87,712 | 0.759 | 56,547 | 55.26 |
| v32 | 32 targets, two banks, early restart | 1,026.2 | 100,042 | 0.777 | 55,267 | 53.86 |
| vboth | v32 with JAL predecode enabled | 921.4 | 95,160 | 0.782 | 54,881 | 59.56 |
| earlytage (prior) | 32 targets, RAM, four banks, speculative | 708.4 | 104,940 | 0.787 | 54,552 | 77.00 |
| wram | Same earlytage configuration after changes | 791.2 | 103,873 | 0.787 | 54,538 | 68.93 |
| vxor | wram with register targets | 970.8 | 112,578 | 0.787 | 54,538 | 56.18 |
| vshort | vxor with pair predecode and four snapshots | 988.7 | 109,705 | 0.782 | 54,897 | 55.53 |
| wfour | vxor with pair predecode and resolved history | 996.6 | 113,364 | 0.780 | 55,056 | 55.25 |

Use `--bpu tage:64:32:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4+fill:pipe+restart:early` for the fastest measured run. Relative to four-way Bimodal, v32 reduced estimated execution time by 5.63% at 27.83% more area. The registered midtage variant lost 25.2 MHz. The default stays unchanged.

| Profile | ISA | MHz | MHz with 350 ps instruction input delay |
| --- | --- | ---: | ---: |
| v16 | RV32IM | 1,023.3 | 930.2 |
| v32 | RV32IM | 1,026.2 | 967.6 |
| v16-i | RV32I | 965.7 | 928.5 |
| v32-i | RV32I | 984.9 | 951.4 |
| vxor | RV32IM | 970.8 | 932.0 |

Run `CONTROL_DIRECTION=1 just test-control` for the profiles. All six added runs matched 56 reference output words and the retirement trace. The v32 and vxor traces also matched with intermittent instruction backpressure. The Core suite passed 91 tests across 70 integer configurations including [stalled corrections](../crates/nzea/core/tests/core/staged_order.sv). Randomized BTB checks passed 25,001 cycles each for v16 and vxor. Frequency and area reports are under `build/control/rtl-<profile>/{synth,io350}/NzeaCore.rpt` and `synth/synth_stat.txt`. The synthesis directories wbim, wreg and wram correspond to control runs mid4, midtage and earlytage.

## Pipelined BTB fills and early restart

The [BTB](../nzea_core/src/front/ifu/bp/Btb.scala) accepts one update per cycle with `+fill:pipe`. Tag matching precedes replacement and writeback by one cycle. A younger update to the same set sees the pending write, including the eviction of its old tag. Fetch still reads the pre-write contents on a collision. Only allocations advance the round-robin pointer. The direct fill remains the default and the only option for a direct-mapped BTB.

With `+restart:early`, [fetch](../nzea_core/src/front/ifu/Ifu.scala) changes the PC and epoch on the edge accepting a corrected response. It suppresses the younger request on that cycle and can request the corrected PC one cycle sooner. Either jump predecode or staged TAGE supplies the correction. The default `+restart:registered` keeps the response-to-PC path split across two cycles. An execution redirect takes priority in both modes.

The 16-entry profiles use four ways, low-bit indexing, register targets, a 64-counter base, pair predecode, two stack entries and four return tags. The staged two-bank TAGE variants use the tables and four snapshots of `compact`. All rows measure the same RV32IM control workload. The correction column counts fetch changes including jumps. The redirect column counts conditional redirects at execution.

| Profile | Comparison | Cycles | Corrections | Redirects | Core cell area | Setup at 1 GHz |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| base16 | Bimodal, direct fill | 58,480 | 1,399 | 1,537 | 78,960.00 | −18 ps |
| mid4 | base16 with pipelined fill | 58,476 | 1,399 | 1,536 | 78,263.08 | +24 ps |
| base16t | Two-bank TAGE, direct fill | 58,893 | 2,638 | 969 | 85,419.32 | −15 ps |
| midtage | base16t with pipelined fill | 58,887 | 2,636 | 969 | 86,430.40 | +6 ps |
| fast4 | mid4 with 8 targets | 62,364 | 1,399 | 2,508 | 74,621.68 | −9 ps |
| pair32 | mid4 with 32 targets | 56,364 | 1,399 | 1,008 | 84,895.72 | −86 ps |
| pair32t | midtage with 32 targets | 56,956 | 1,949 | 925 | 90,429.08 | −86 ps |
| reg4 | pair32 with both predecoders | 56,171 | 1,605 | 1,008 | 87,124.24 | −58 ps |
| fill4 | four with pipelined fill | 56,055 | 1,599 | 979 | 88,210.64 | −127 ps |
| early4 | fill4 with early restart | 54,467 | 1,599 | 979 | 87,351.32 | −373 ps |
| filltage | staged with pipelined fill | 56,455 | 2,132 | 820 | 107,535.68 | −246 ps |
| earlytage | filltage with early restart | 54,552 | 2,131 | 820 | 104,939.80 | −412 ps |
| early8 | compact with early restart | 58,440 | 3,711 | 924 | 75,472.88 | −182 ps |

For this workload, `mid4` was the fastest measured profile meeting the 1 GHz pre-layout constraint. Select it with `--bpu bimodal:64:16+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+ways:4+fill:pipe`. Compared with the default, cycles fell 11.09% and mapped area rose 17.84%. With the same target capacity, `midtage` removed 567 conditional execution redirects, yet took 411 more cycles and 10.44% more area. Early restart saved 1,903 cycles on the large staged TAGE profile. Every measured early restart missed setup. At 32 entries, pipelining the original XOR-indexed Bimodal BTB moved the critical endpoint from the replacement pointer to the BTB read port. The analogous TAGE build became limited by tagged training.

| Profile | ISA | Core cell area | Setup | Setup with 350 ps instruction input delay | Hold |
| --- | --- | ---: | ---: | ---: | ---: |
| mid4-i | RV32I | 58,581.04 | +26 ps | +26 ps | +67 ps |
| mid4 | RV32IM | 78,263.08 | +24 ps | +24 ps | +67 ps |
| midtage-i | RV32I | 65,786.28 | +18 ps | +8 ps | +67 ps |
| midtage | RV32IM | 86,430.40 | +6 ps | +6 ps | +67 ps |

All 13 new [profiles](../crates/nzea/core/tests/control/check.nu) matched the reference 42,925 retirements and 56 output words. The early four-bank TAGE trace also matched under intermittent fetch backpressure. The Core suite passed 91 tests covering 66 integer configurations. Separate randomized checks compared 25,001 cycles each of register and RAM BTB traffic against a round-robin model. Run `CONTROL_DIRECTION=1 just test-control` for the one-cycle memory comparisons and `just test nzea_core` for the [replacement](../crates/nzea/core/tests/core/ways_order.sv) and [restart](../crates/nzea/core/tests/core/staged_order.sv) cases. Reports are under `build/control/rtl-<profile>/{synth,io350}/NzeaCore.rpt` with cell area in `synth/synth_stat.txt`.

## Staged TAGE lookup

The optional `+lookup:staged` mode uses the base PHT, BTB and return stack for the initial fetch. The [predictor](../nzea_core/src/front/ifu/bp/Bpu.scala) registers the lookup PC and history before the tagged read and delays the base direction to match. [Fetch](../nzea_core/src/front/ifu/Ifu.scala) reserves a snapshot when a request transfers. The following cycle supplies the tagged evidence and direction through a bypass or writes the reserved slot for a delayed response. A conditional instruction can redirect to its decoded B-immediate target even on a BTB miss. On a direction change, decode and speculative history see the corrected path. Only an accepted response schedules a correction. An older redirect wins.

The [RV32IM profiles](../crates/nzea/core/tests/control/check.nu) use the same control workload and timing constraints as the direction comparison below. The monitor checked each staged prediction against the longest matching bank or its saved base prediction, then checked the decoded branch destination and training snapshot. All six new runs matched 56 output words and 42,925 retired instructions. The conditional redirect count includes only execution-stage redirects. Early corrections also discard work, and some are flushed before execution.

| Profile | BTB and TAGE configuration | Cycles | Early branch corrections | Conditional redirects | Core cell area | Setup at 1 GHz |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| inline8 | 8 targets, two banks, inline | 62,196 | 0 | 2,466 | 71,785.00 | −294 ps |
| compact | Same tables, staged | 61,757 | 2,313 | 926 | 81,008.48 | +1 ps |
| compact2 | compact with two snapshots | 61,897 | 2,355 | 958 | 73,454.64 | −152 ps |
| fast8 | 8 targets, 32 counters, one bank, staged | 62,613 | 2,422 | 1,203 | 80,214.12 | +37 ps |
| stage8 | 8 targets, four banks, speculative, staged | 60,119 | 1,965 | 789 | 87,305.12 | −240 ps |
| full (prior) | 32 targets, four ways, four banks, speculative, inline | 55,875 | 0 | 934 | 101,084.20 | −523 ps |
| staged | Same tables as full, staged | 56,455 | 538 | 820 | 106,825.88 | −173 ps |

With the compact tables, staging saved 439 cycles and raised mapped area by 12.85%. Of the early corrections that reached execution, 1,907 corrected a wrong fast prediction and 372 reversed a correct prediction. With four ways, staging cost 580 cycles and 5.68% area while improving setup by 350 ps. Its worst path ends at the BTB replacement pointer. The previous four-way Bimodal profile remains cheaper and faster on this input.

The compact option is `--bpu tage:64:8:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged`. Its RV32I build measured 60,569.32 area and +9 ps setup. Hold slack was +67 ps on RV32I and RV32IM. An extra 350 ps delay on the 136 instruction response inputs left the same worst setup slacks for both, and +37 ps for RV32IM fast8. These are pre-layout sensitivity checks. A 1 ps margin gives little room for routing. Reports are in `build/control/rtl-<profile>/{synth,io350}/NzeaCore.rpt`, with `compact-i` for RV32I. Run `CONTROL_DIRECTION=1 just test-control` for the instruction traces and `just test nzea_core` for the [stall and redirect checks](../crates/nzea/core/tests/core/staged_order.sv).

## Direction prediction and BTB allocation

The default stays at `bimodal:64:4`. The [direction profiles](../crates/nzea/core/tests/control/check.nu) use the same RV32IM CQ4 Core, Execute bypass, one-cycle memory model and control program as the earlier measurements. All direction profiles matched the 56 host output words and the reference trace of 42,925 retirements. [The history monitor](../crates/nzea/core/tests/control/control.sv) checked each training snapshot against the original request through flushes and predecode corrections. Each history profile trained on 5,304 conditional branches.

| Profile | Direction and target allocation | Cycles | Conditional redirects | All execution redirects | Cell area | Setup at 1 GHz |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| im (prior default) | Bimodal 64, shared 4 | 65,772 | 2,657 | 4,796 | 66,415.44 | +29 ps |
| pair (prior) | Bimodal 64, shared 4 | 62,308 | 2,657 | 3,033 | 69,902.28 | +25 ps |
| low | Bimodal 64, conditional 8 | 62,176 | 2,461 | 2,847 | 72,358.72 | +23 ps |
| plain | Bimodal 64, shared 32 | 59,178 | 1,957 | 2,150 | — | — |
| split | Bimodal 64, split 32 | 58,377 | 1,753 | 1,946 | — | — |
| cond | Bimodal 64, conditional 32 | 57,347 | 1,302 | 1,495 | 84,001.40 | −223 ps |
| gshare | GShare 64, 6 bits, conditional 32 | 59,127 | 1,747 | 1,940 | 83,203.68 | −452 ps |
| tage (prior) | TAGE 64 + four banks, conditional 32 | 56,963 | 1,206 | 1,399 | 102,364.36 | −543 ps |
| direct | Same TAGE, current direct training | 56,963 | 1,206 | 1,399 | 98,568.96 | −518 ps |
| pipe | TAGE, pipelined training | 56,963 | 1,206 | 1,399 | 98,374.92 | −514 ps |
| spec | pipe with speculative history | 56,855 | 1,179 | 1,372 | 98,568.40 | −609 ps |
| both | spec with two ways | 57,195 | 1,264 | 1,457 | 101,281.32 | −560 ps |
| full | spec with four ways | 55,875 | 934 | 1,127 | 101,084.20 | −523 ps |
| gspec | gshare with speculative history | 59,335 | 1,799 | 1,992 | 82,328.12 | −546 ps |
| two | cond with two ways | 57,291 | 1,288 | 1,481 | 87,118.92 | −230 ps |
| four | cond with four ways | 56,059 | 980 | 1,173 | 88,359.88 | −173 ps |
| low4 | low with four ways | 62,364 | 2,508 | 2,894 | 72,652.44 | +24 ps |
| wide | Bimodal 512, conditional 32 | 56,939 | 1,200 | 1,393 | 100,483.60 | −369 ps |
| wideg | GShare 512, 9 bits, conditional 32 | 58,887 | 1,687 | 1,880 | — | — |

The 32-entry profiles use a RAM BTB, both predecoders, a two-entry stack and four independent return tags. All except `plain` use XOR indexing. Holding those choices fixed, reserving targets for conditional branches saved 451 execution redirects over `split`. TAGE saved another 96 over `cond`. Its tables use 992 bits including valid flags, compared with 1,024 bits for the 512 two-bit counters in `wide`. Those budgets exclude snapshots and history. On this input `wide` saved 24 cycles over `direct`. None of the synthesized 32-entry profiles met 1 GHz.

The current `tage` profile reproduces `direct`. The earlier area and timing predate the shared tagged write logic. Direct and pipelined training gave identical execution traces. Pipelining moved the worst path from the training PC and tagged write to the fetch lookup, with only 4 ps improvement in setup. The speculative history monitor reconstructs every lookup from actual EX outcomes and the queue of accepted instructions. Speculation saved 27 conditional redirects on TAGE and added 52 on GShare.

At 32 targets, four-way Bimodal saved 1,288 cycles over `cond` for 5.19% more mapped Core area. The worst path ends at the BTB replacement pointer. Four-way TAGE saved another 184 cycles at 14.40% more area and a lower estimated frequency (657 versus 853 MHz). Its FOC total fell by 168 cycles while contact rose by eight. At eight targets, four ways added 188 cycles over `low`. These results include the effect of changing the index width and apply to this workload only.

The `low` profile uses `bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional`. It saves 5.47% of total cycles at 8.95% more area than the default. Compared with `pair` it saves only 132 cycles and increases both measured kernel totals slightly. RV32I area was 51,702.28 with +17 ps setup. Both XLEN-32 builds had +67 ps hold. These are pre-layout results under the standard timing constraints. The input delay sweep above covers the staged profiles indicated there.

Run `CONTROL_DIRECTION=1 just test-control` to include the direction profiles. Set `CONTROL_RAS=1` as well for the older comparisons. See `build/control/summary.json` and `build/control/rtl-<profile>/synth/{synth_stat.txt,NzeaCore.rpt}`. The RV32I directory is `rtl-low-i`. The Core suite passed 91 tests including 58 integer configurations with [direction checks](../crates/nzea/core/tests/core/direction_order.sv) and [BTB replacement checks](../crates/nzea/core/tests/core/ways_order.sv) on both XLENs.

```bash
export CLK_FREQ_MHZ=1000
d=build/control/rtl-tage
nu synth/flow/synth.nu "$d" "$d/synth"
nu synth/flow/sta.nu "$d/synth"
```

## Predictor configuration and jump predecode

[Core and Tile](../nzea_cli/src/Main.scala) accept the same `--bpu` option. Omitting it keeps the [shared baseline](../nzea_core/src/config/BpuConfig.scala) at `bimodal:64:4`. Use `off` for sequential fetch. All choices are made at elaboration time. The FPGA wrapper uses the shared baseline. The board CLI has no predictor override.

| Token | Effect when selected | Behavior when omitted |
| --- | --- | --- |
| `bimodal:P:B` | P direction counters and B total targets, each a power of two of at least two | 64 counters and four targets |
| `gshare:P:B:H` | XOR folded H-bit conditional history into the PHT index. H ranges from 1 to 256 | Explicit H |
| `tage:P:B:C:U:N/H/T[,N/H/T...]` | P base counters, B targets, C-bit tagged counters (2–8) and U-bit usefulness (1–8). Each bank specifies power-of-two depth N ≥ 2, strictly increasing history H (1–256) and tag bits T (2–30) | Explicit banks |
| `+targets:shared`, `split` or `conditional` | Shared trains all transfers. Split gives jumps an unconditional BTB bit. Conditional reserves BTB slots for conditional branches and needs separate return tags when using a stack | Shared for bimodal, split for history predictors. History excludes jumps and rejects shared |
| `+index:low` or `xor` | Direct BTB index or XOR of two adjacent word-PC fields | Low |
| `+read:next` or `ahead` | Issue the BTB read from the final next PC or predict the set before redirects | Next |
| `+target:full` or `page` | Store the word address or a 12-bit region-relative target. Page requires `+targets:conditional` | Full |
| `+ways:N` | Power-of-two BTB associativity with at least two sets. Multiway tables require zero protection | One |
| `+lookup:inline` or `staged` | Defer TAGE direction selection to the response stage independently of training latency | Inline |
| `+train:direct` or `pipe` | Pipeline tagged bank updates by one cycle with same-row forwarding. Pipe requires TAGE | Direct |
| `+history:resolved` or `spec` | Select the history source for GShare and TAGE | Resolved |
| `+snapshots:N` | Power-of-two fetch snapshot depth ≥ 2 for GShare and TAGE | Eight |
| `+ras:D` | D return addresses for any positive D | No stack |
| `+pht:regs` or `+pht:ram` | Select register array or synchronous RAM for counters | Registers up to 64 entries, RAM above |
| `+btb:regs` or `+btb:ram` | Select register array or synchronous RAM for targets | RAM |
| `+protect:N` | Protect a reused BTB slot against N conflicting updates, zero disables protection | 15 for direct-mapped tables up to four entries, zero otherwise |
| `+returns:btb` or `+returns:N` | Store the return bit in the BTB or build N independent tags, a power of two of at least two. Requires a stack | With a stack, one independent tag per BTB slot up to four slots, inline above |
| `+predecode:off`, `jal`, `pair` or `both` | Select JAL and adjacent AUIPC/JALR handling independently | Off |

Options may appear in any order. Duplicate or unsupported options fail parsing. The base PHT retains two-bit counters. [TAGE](../nzea_core/src/front/ifu/bp/Direction.scala) uses register banks. The longest matching history wins, and a direction miss allocates the shortest eligible longer history. The provider gains or loses usefulness on disagreement with its alternate. Blocked allocation ages eligible rows. The base trains on every resolved conditional branch.

[Fetch](../nzea_core/src/front/ifu/Ifu.scala) keeps history and bank predictions locally, leaving the bus user field unchanged. Resolved mode shifts conditional outcomes at registered training. Speculative mode uses the current EX result, then appends the predictions of the held decode slot and the accepted fetch response. A redirect excludes both younger slots from the first restarted lookup. Rebuilding from the resolved register avoids repeated shifts on stalls. An outstanding request contributes only once its response identifies a conditional branch. Redirects discard younger snapshots while preserving the resolving branch. Inline lookup and two-slot staged queues accept a replacement when the full queue delivers its head. Deeper staged queues wait until the following cycle to reuse a full slot, removing decode readiness from the fetch PC path.

The [BTB](../nzea_core/src/front/ifu/bp/Btb.scala) compares full word tags and reads the previous value on a simultaneous write. A multiway BTB uses a register tag directory and one target array per way. Updates refresh a matching way in place. Each set advances its round-robin pointer only on allocation. Changing associativity changes the set index width and therefore also the PC slices used by XOR indexing. The index hash for separate return tags and the register stages are fixed. RAM here denotes the RTL storage model. Physical mapping depends on the synthesis flow.

[JumpPredecode](../nzea_core/src/front/ifu/bp/JumpPredecode.scala) examines accepted fetch responses whose original prediction was sequential. Pair mode tracks a nonzero AUIPC destination until the next accepted instruction and checks the JALR source and function. The correction is registered, discards younger responses by changing the epoch and yields to an older redirect. [jump_order.sv](../crates/nzea/core/tests/core/jump_order.sv) checks stalls, stale responses, signed offsets, JALR alignment, prior predictions and redirect priority on both XLENs.

| RV32IM configuration | Cycles | Fetch corrections | Execution redirects | Worst FOC | Worst contact | Cell area |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Default | 65,772 | 0 | 4,796 | 9,453 | 7,605 | 66,415.44 |
| RAS(2) | 63,503 | 0 | 4,228 | 9,137 | 7,342 | 69,404.44 |
| RAS(2), register BTB, pair | 62,308 | 1,195 | 3,033 | 8,960 | 7,244 | 69,902.28 |
| RAS(2), register BTB, both | 62,125 | 1,567 | 2,850 | 8,935 | 7,210 | 74,568.20 |

All 762 calls in this control workload used AUIPC/JALR. Pair mode moved those 762 and 433 other JALR redirects to fetch. It saved 5.27% of the default cycles at 5.25% more RV32IM area. Fetch corrections count accepted responses whose predicted PC changed, including speculative instructions. Execution redirects count mispredictions on the retired path. The counts have different denominators. The remaining 2,850 execution redirects with both modes are 2,657 conditional branches and 193 returns.

At 1 GHz before layout, pair mode passed on RV32I and RV32IM with +2 and +25 ps setup, including the 350 ps input check. RV32I area was 48,623.68. Both modes together gave −13 and +23 ps and RV32I area of 48,331.92. The default results match the [previous table](#return-prediction-and-queue-occupancy). Reports are under `build/returns/{basebp,pair,regs}/riscv32i{,m}/{synth,io350}/NzeaCore.rpt`. The combined mode with `+protect:7` took 62,622 cycles and missed RV32IM setup by 21 ps.

`just test nzea_core` passed 90 tests including 38 integer configurations. `just test nzea_top` passed two. `CONTROL_RAS=1 just test-control` checked 56 host output words across eight profiles and identical retirement traces across all seven RV32IM runs. The default IM and IMF execution traces were unchanged. The explicit `+ras:2+returns:btb` override reproduced the older 65,701-cycle execution trace.

```bash
export CLK_FREQ_MHZ=1000
d=build/returns/pair/riscv32im
just dump --target core --isa riscv32im --flow yosys --bpu bimodal:64:4+ras:2+btb:regs+predecode:pair --outDir "$d"
nu synth/flow/synth.nu "$d" "$d/synth"
nu synth/flow/sta.nu "$d/synth"
```

## Return prediction and queue occupancy

On 2026-12-17 the optional `bimodal:64:4+ras:2` configuration saved 2,269 cycles (3.45%) over the default RV32IM Core on the [control workload](../crates/nzea/core/tests/control/check.nu). Both used CQ4 and Execute bypass. The default stays at `bimodal:64:4`. Enabling the stack and return tags increased mapped area by 4.50% on RV32IM and 6.50% on RV32I.

| RV32IM predictor | Cycles | Redirects | Return misses / 761 | Worst FOC | Worst contact |
| --- | ---: | ---: | ---: | ---: | ---: |
| Default | 65,772 | 4,796 | 761 | 9,453 | 7,605 |
| RAS(2) with return bits in the BTB, before the queue change | 65,701 | 4,778 | 743 | 9,453 | 7,605 |
| RAS(2) with independent tags | 63,503 | 4,228 | 193 | 9,137 | 7,342 |

A protected BTB slot can reject a return for many iterations. With a RAS and at most four BTB slots, [Btb](../nzea_core/src/front/ifu/bp/Btb.scala) now trains a separate return tag on every taken pop. The index mixes the word index with the low page number bits. Those page bits remain in the tag, so the index and tag still identify the full word address. A lookup sees the old tag on a simultaneous update. An empty stack falls back to the ordinary prediction. Larger tables keep a pop bit per BTB entry. [return_order.sv](../crates/nzea/core/tests/core/return_order.sv) exercises rejected fills, aliases, simultaneous updates, pop with push, stack clear, fallback and reset.

The timing comparison includes the immediate decoder below and the CSR fix in `f7f35214`. With the previous occupancy counter, the default RV32I path from the execution operands to the counter missed 1 GHz by 7 ps. [CompletionQueue](../nzea_core/src/back/completion/CompletionQueue.scala) now derives empty and full from the entry valid bits. A full queue can still accept a replacement on retirement. Yosys SAT induction on both generated CQ4 variants proved acceptance and empty status equivalent to a reference counter from an empty queue, assuming `slotRelease` implies `canAccept`.

| Core at 1 GHz | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area | Setup at 350 ps input delay (ps) |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I default | 1021.558 | +21 / +67 | +63 / +95 | 44,498.72 | −22 |
| RV32I RAS(2) | 1024.827 | +24 / +67 | +56 / +95 | 47,391.96 | Slightly negative (999.969 MHz) |
| RV32IM default | 1029.538 | +29 / +67 | +82 / +73 | 66,415.44 | +18 |
| RV32IM RAS(2) | 1039.343 | +38 / +67 | +72 / +73 | 69,404.44 | +13 |

All four [pre-layout runs](#reproduction-and-checks) passed the standard constraints with zero TNS and zero Yosys check problems. The last column adds 350 ps of delay to the 136 instruction response inputs. Both RV32I variants miss setup into ID/IS in that check. Actual Tile input delay and post-route timing remain open. Local reports are under `build/returns/{valid,validras}/riscv32i{,m}/{synth,io350}/NzeaCore.rpt`.

All 89 tests in `just test nzea_core` passed across 30 integer simulation configurations. In the nested call test on RV32I, RV32IM, RV64I and RV64IM, enabling the two-entry stack reduced return misses from 10 to 2 and cycles from 227 to 195.

`CONTROL_RAS=1 just test-control` matched all 56 host output words for six profiles. All five RV32IM runs produced identical retirement traces for 42,925 commits. Both default profiles retained their prior execution and retirement traces. RV32IMF took 12,697 cycles. To reproduce the RAS timing run in the development shell, use the following commands with either integer ISA.

```bash
export CLK_FREQ_MHZ=1000
d=build/returns/validras/riscv32im
just dump --target core --isa riscv32im --flow yosys --bpu bimodal:64:4+ras:2 --outDir "$d"
nu synth/flow/synth.nu "$d" "$d/synth"
nu synth/flow/sta.nu "$d/synth"
```

## Immediate decode timing

On 2026-12-17 [Idu](../nzea_core/src/front/idu/Idu.scala) changed from selecting six full-width immediates to selecting each group of bits from its possible sources. Bit 11 takes instruction bit 7 for branches and bit 20 for JAL. The other cases use the sign or zero. This removes the default I-format decode from the bit 11 path. The decode tables, pipeline boundaries and default constraints are unchanged from `5e0f433c`.

| Default Core at 1 GHz | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area vs `5e0f433c` | Setup at 350 / 500 ps input delay (ps) |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I | 1033.207 | +32 / +67 | +60 / +95 | 44,458.40 (−0.79%) | +32 / −99 |
| RV32IM | 1018.737 | +18 / +67 | +41 / +73 | 65,395.96 (+0.15%) | +12 / −138 |

Both [default pre-layout runs](#reproduction-and-checks) had zero setup and hold TNS and zero Yosys check problems. The separate [input delay sweep](#fetch-and-decode-latency) used the same 136 `ibus_resp_*` inputs as before. At 350 ps RV32IM gained 20 ps of setup margin on the worst path, which now ends at ID/IS immediate bit 11. Its default setup margin dropped by 3 ps. Both Cores still fail at 500 ps. Tile arrival times and post-route margins remain open.

Yosys SAT proved all combinational Idu outputs equivalent to the previous RTL for every input on RV32I, RV32IM, RV64I, RV64IM and RV32IMF. The independent [immediate check](../crates/nzea/core/tests/core/imm_decode.sv) passed on all five. It covers arbitrary payloads for one instruction per format and a reserved opcode. After generating RTL, run this example in the development shell. Set `XLEN` to 64 for RV64.

```bash
yosys -Q -p "read_verilog -sv build/core/yosys/riscv32i/Idu.sv crates/nzea/core/tests/core/imm_decode.sv; chparam -set XLEN 32 imm_decode; prep -top imm_decode -flatten; opt_clean -purge; sat -verify -prove mismatch 0 -show-inputs"
```

All 89 tests in `just test nzea_core` passed, including 26 integer simulation configurations. The default RV32I, RV32IM, RV64I and RV64IM issue tests still took 52, 93, 54 and 127 cycles including drain. In `just test-control`, execution traces, retirement traces and all 56 output words matched the prior run byte for byte for both profiles. RV32IM took 65,772 cycles for 42,925 commits and RV32IMF took 12,697 cycles for 1,461 commits. RV32IMF timing was outside this run.

## Small BTB replacement

On 2026-12-17 the default RV32IM control run took 65,772 cycles, down 3.42% from the [shortened front end](#fetch-and-decode-latency) and 10.49% from `4cccc5ba`. The three runs used CQ4, Execute bypass, bimodal 64:4 and no RAS. Both front-end changes landed in `5e0f433c`.

For tables of up to four entries, [Btb](../nzea_core/src/front/ifu/bp/Btb.scala) leaves the first fill of an empty slot eligible for immediate eviction. An accepted update to an occupied slot protects it against the next 15 conflicting taken updates. A matching word offset within a 4 KiB page or two consecutive taken updates with the same offset can write immediately. A partial match across pages can replace an entry early. Prediction still compares the full stored tag. Larger tables retain the original replacement policy.

| RV32IM metric | After shortening fetch | With BTB change |
| --- | ---: | ---: |
| Redirects / idle cycles | 5,379 / 21,516 | 4,796 / 19,184 |
| Conditional / plain JALR / plain JAL misses | 3,034 / 629 / 193 | 2,657 / 433 / 183 |
| Call / return misses | 762 / 761 | 762 / 761 |
| IPC over 42,925 commits | 0.6303 | 0.6526 |
| Longest measured FOC / contact step | 9,828 / 7,957 | 9,453 / 7,605 |
| Nested call test cycles / return misses | 247 / 13 | 227 / 10 |

The 583 fewer redirects account for all 2,332 saved cycles. In `just test-control` both IM and IMF matched the 56 host output words and their respective baseline retirement traces byte for byte. IMF took 12,697 cycles, down from 12,711. The separate nested call test uses `+calls` in [issue_order.sv](../crates/nzea/core/tests/core/issue_order.sv). Protecting the very first fill in an earlier trial increased that test to 251 cycles. [btb_order.sv](../crates/nzea/core/tests/core/btb_order.sv) checks cold fills, repeated targets, collision limits, read-first behavior, reset and cross-page aliases.

| Default Core at 1 GHz | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area vs shortened front end | Setup at 350 / 500 ps input delay (ps) |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I | 1033.059 | +32 / +67 | +40 / +95 | 44,814.56 (+1.90%) | +32 / −106 |
| RV32IM | 1021.178 | +21 / +67 | +65 / +73 | 65,299.64 (−0.58%) | −8 / −158 |

Both integer netlists passed the [default pre-layout checks](#reproduction-and-checks) with zero TNS and zero Yosys check problems. Each gained 58 flops. Area includes changes to combinational mapping across the Core. The last column repeats the separate instruction response delay sweep below. RV32IM setup at 350 ps fell from +25 to −8 ps on the path into ID/IS. At 330 ps it passed with +12 ps. Actual Tile input timing and RV32IMF STA remain open.

## Fetch and decode latency

On 2026-12-17 the default CQ4 Core removed the IF/ID register after the instruction response buffer. The comparison starts at `4cccc5ba` with Execute bypass, bimodal 64:4 and no RAS. With an unstalled fetch bus the gap from a mispredicted return to the next instruction entering execution fell from five idle cycles to four. The `+calls` case in [issue_order.sv](../crates/nzea/core/tests/core/issue_order.sv) checks the upper bound on each miss.

| ISA | Issue cycles through MMIO | Control cycles | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| RV32I | 49 → 47 | — | 1047.476 | +45 / +67 | +71 / +95 | 43,978.20 (−0.56%) |
| RV32IM | 90 → 88 | 73,484 → 68,104 | 1025.849 | +25 / +67 | +65 / +73 | 65,679.04 (−1.23%) |

In `just test-control` the RV32IM binary retired the same 42,925 instructions in 7.32% fewer cycles. IPC rose from 0.5841 to 0.6303. The same 5,379 redirects cost 21,516 cycles, down from 26,895. The first instruction reached execution one cycle earlier. Across three [measured steps](#a0-a4-and-a5-matched-control-kernels) after warmup, the longest FOC step fell from 10,625 to 9,828 cycles and the longest contact step from 8,513 to 7,957. RV32IMF fell from 12,753 to 12,711 cycles. Both profiles matched all 56 host output words and their respective baseline commit traces byte for byte.

Both integer Cores passed the [1 GHz pre-layout checks](#reproduction-and-checks) with zero TNS and zero Yosys check problems. The default SDC leaves input arrival times unspecified. With an empty response buffer, instruction inputs can now reach ID/IS through decode in one cycle. Separate STA runs on the same netlists applied `set_input_delay -clock core_clock -max` to every `ibus_resp_*` input. At 350 ps, worst setup slack was +16 ps for RV32I and +25 ps for RV32IM. At 500 ps it was −134 ps and −112 ps. These are sensitivity checks. Tile integration must establish the actual arrival times. RV32IMF timing was outside this run.

## GPR forwarding and issue throughput

On 2026-12-17 the default CQ4 Core passed 1 GHz with multiple outstanding writes to the same GPR. The previous RTL is `b092c157` and A0 is `ba5b4b69`. Each `issue_order` measurement ends at the MMIO finisher's retirement, inclusive. The [timing flow](#reproduction-and-checks) and constraints are unchanged.

| ISA | Commits | Cycles A0 → previous → current | IPC previous → current | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area vs previous |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| RV32I | 15 | 50 → 52 → 49 | 0.2885 → 0.3061 | 1026.581 | +26 / +67 | +49 / +95 | 44,227.40 (−1.99%) |
| RV32IM | 22 | 99 → 93 → 90 | 0.2366 → 0.2444 | 1019.464 | +19 / +67 | +37 / +73 | 66,495.52 (+0.75%) |

Both mapped Cores have zero setup and hold TNS and zero Yosys check problems. The branch unit prepares both possible outcomes while the borrow scan runs. The CQ computes both occupancy changes before push and pop resolve. The analysis uses the H7CL typical corner before layout. The control workload and RV32IMF results below belong to the earlier revision.

Pulse matched all `(next_pc, rd, value, mmio, csr)` retirement samples through the finisher for each ISA. RV32I issued the two `x5` writes at trace cycles 17 and 18 instead of 17 and 35. The dependent `x18` pair issued at 45 and 46 instead of 47 and 49. The testbench cycle counter starts three cycles after the trace clock. To inspect the `+wave` trace, run the following from the repository root.

```bash
target/release/pulse_cli --wave build/ipc/after/trace.vcd eval \
  --event crates/nzea/core/src/middle/issue-legacy.pulse tb.dut.middle.isu I \
  --eval 'sample(I.uop_move && I.decoded_bits_rd_index == 5,cycle)' \
  --eval 'sample(I.uop_move && I.decoded_bits_rd_index == 18,cycle)' \
  --eval 'sample(commit && mmio,cycle+1)'
```

The short regressions covered RV32IM with CQ depths 0, 2, 4 and 8, all four integer ISAs at depth 4, and reverse-order responses to two loads targeting one GPR at depths 2, 4 and 8. RV32I and RV32IM also passed memory ordering, delayed ACK, FENCE, branch recovery and interrupt cases. RV32IM passed reset during a long operation.

## Core timing at 1 GHz

On 2026-12-16, the default RV32I and RV32IM Cores passed **1.000 ns** and RV32IMF passed **1.923 ns** (520 MHz). All three had zero setup and hold TNS and zero Yosys check problems. The 2 ns Core results later in this file describe earlier iterations. These runs use Yosys 0.68 and iEDA iSTA on the mapped NzeaCore with the icsprout55 H7CL typical library at 1.2 V, 25 °C. The configuration retains CQ4, Execute bypass, bimodal 64:4 and no RAS. Only the synthesis and STA clock target changes. No new timing exceptions or platform clock changes were used.

### Timing and area

A0 is the pre-refactor tree at `ba5b4b69`. Start is the uncommitted post-refactor RTL saved before this timing work. Each ISA uses the same target across rows. MHz is the main register path estimate from `NzeaCore.rpt`. The two slack columns give setup / hold in ns. Cell area comes from `synth_stat.txt`.

| ISA | Revision | MHz | Cell area | Core slack | Gating slack | Worst register path |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| RV32I | A0 | 913.122 | 42,060.20 | −0.095 / +0.067 | −0.018 / +0.107 | CSR read address[10] → integer src1[5] |
| RV32I | Start | 753.212 | 41,884.64 | −0.328 / +0.067 | −0.215 / +0.106 | integer src2[10] → PHT readTrained |
| RV32I | Final | 1023.522 | 45,123.68 | +0.023 / +0.067 | +0.085 / +0.095 | integer src2[1] → BTB predicted target[3] |
| RV32IM | A0 | 972.064 | 60,642.68 | −0.029 / +0.067 | +0.038 / +0.073 | BTB readPc[19] → instruction bus user[67] |
| RV32IM | Start | 748.057 | 60,404.12 | −0.337 / +0.067 | −0.286 / +0.073 | instruction bus address[3] → BTB readPc[31] |
| RV32IM | Final | 1028.323 | 66,001.88 | +0.028 / +0.067 | +0.046 / +0.073 | integer src1[4] → completion queue count[2] |
| RV32IMF | Start | 412.022 | 93,497.60 | −0.504 / +0.067 | −0.415 / +0.073 | FP operand A[12] → decode input[27] |
| RV32IMF | Final | 522.880 | 96,500.88 | +0.011 / +0.067 | +0.045 / +0.073 | FP toInt.magGeOne → FP result[19] |

Area grew **7.73%, 9.27% and 3.21%** from Start for I, IM and IMF. The integer mapping uses a fanout target of 12 and selective upsizing. The FP Core uses the existing ABC remapping pass. Repeating the measurements with the **final mapping on all revisions** isolates the RTL contribution.

| ISA | A0 MHz / area | Start MHz / area | Final MHz / area |
| --- | ---: | ---: | ---: |
| RV32I | 909.036 / 45,863.16 | 713.146 / 44,231.32 | 1023.522 / 45,123.68 |
| RV32IM | 930.679 / 65,515.24 | 726.034 / 64,183.56 | 1028.323 / 66,001.88 |
| RV32IMF | unavailable | 452.677 / 97,344.80 | 522.880 / 96,500.88 |

The RTL compares the predicted address and aligned MMIO blocks against the sum in parallel with address generation. It preserves the prefix network for PC increments, shortens buffered bus control and removes a redundant CSR bypass from queued issue. Small PHTs register the lookup index and delay the write to preserve read-first behavior. FP conversion and partial products now share work across existing stages. The tests below observed no additional cycles.

### IPC and elapsed time

The issue-order measurement counts rising edges after reset through the MMIO finisher's retirement, inclusive. It excludes the drain and following spin instruction. The control run counts through finisher acceptance as defined by `control.sv`. Times equal cycles divided by MHz. For A0 and Start the calculation uses their estimated maximum frequencies, giving those implementations the benefit of the estimate. For Final it uses the verified targets of 1000 or 520 MHz. The estimates assume identical bus latency in cycles at each frequency.

| Workload | Commits | A0 cycles / IPC / µs | Start cycles / IPC / µs | Final cycles / IPC / µs | Throughput vs A0 |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I issue_order | 15 | 50 / 0.3000 / 0.05476 | 52 / 0.2885 / 0.06904 | 52 / 0.2885 / 0.05200 | +5.30% |
| RV32IM issue_order | 22 | 99 / 0.2222 / 0.10185 | 93 / 0.2366 / 0.12432 | 93 / 0.2366 / 0.09300 | +9.51% |
| RV32IM control | 42,925 | 85,044 / 0.5047 / 87.488 | 77,480 / 0.5540 / 103.575 | 77,480 / 0.5540 / 77.480 | +12.92% |
| RV32IMF control | 1,461 | unavailable | 12,787 / 0.1143 / 31.035 | 12,787 / 0.1143 / 24.590 | unavailable |

The December 16 RV32I run took two more cycles than A0. The [December 17 run](#gpr-forwarding-and-issue-throughput) recovered that loss. The two control binaries produced the same 56 words as the host reference. Within each ISA the recorded commit traces matched byte for byte across revisions. IMF control throughput increased 26.21% from Start. The slowest of three measured FOC steps after warmup took 11,188 cycles (11.188 µs) on IM and 1,633 cycles (3.140 µs) on IMF. The corresponding contact steps took at most 9,035 and 1,418 cycles. See the [control kernels](#a0-a4-and-a5-matched-control-kernels) for inputs, compiler settings and measurement boundaries.

These are short, local Core simulations and pre-layout timing estimates. Small positive margins leave routing and corner risk. The results do not establish post-route frequency, power, Tile or FPGA timing, full ISA compliance, external FP difftest or closed-loop deadlines.

### Reproduction and checks

Run commands in the project development shell. The equivalent split flow runs `just dump --flow yosys`, `nu synth/flow/synth.nu` and `nu synth/flow/sta.nu` with the same ISA, target and clock. The final reports are `build/core/yosys/<isa>/synth/{synth_stat.txt,synth_check.txt,NzeaCore.rpt}`. A subsequent STA run replaces these files.

```bash
CLK_FREQ_MHZ=1000 just sta --target core --isa riscv32i
CLK_FREQ_MHZ=1000 just sta --target core --isa riscv32im
CLK_FREQ_MHZ=520 just sta --target core --isa riscv32imf
just test-match nzea_core BackStructuralTest
just test-match nzea_core CoreSimTest
just test-fp32
just test-fp-retire
just test-control
```

The 15 structural tests passed. The four integer suites covered 26 configurations. The aggregate invocation reached its time limit in RV64IM, which passed separately with `mill --no-server nzea_core.test.testOnly "*CoreSimTest" -- nzea_core.CoreSimTest.rv64im`. The FP probe passed 62,336 SoftFloat vectors. The retirement test passed 43 events, four traps and one IRQ in 1,614 cycles. Yosys reports out-of-range selects in the standalone imported HardFloat source. The numerical checks cover RTL simulation only.

The following tests use the default generated RV32I modules. The SAT check proves misprediction agrees with the resolved PC comparison and MMIO agrees with the four default device windows. The PHT test checks 4,096 cycles against a read-first reference, including aliases, collisions and one-edge resets. In the old implementation a pending write could keep one entry trained across a one-edge reset. The new 64-entry table clears all counters. A separate comparison with two-edge resets matched the old table over 4,096 cycles.

```bash
root=$PWD
(
  cd build/core/yosys/riscv32i || exit 1
  yosys -p "read_verilog -sv PrefixAdder*.sv LessThan_width32.sv Bru.sv MemPath.sv $root/crates/nzea/core/tests/core/address_match.sv; prep -top address_match -flatten; opt_clean -purge; sat -verify -prove mismatch 0 -show-inputs"
  iverilog -g2012 -s pht_lookup -o /tmp/nzea-pht.vvp Pht.sv "$root/crates/nzea/core/tests/core/pht_lookup.sv"
  vvp /tmp/nzea-pht.vvp
)
```

The local `build/ghz/` directory contains A0 dumps (`a0-riscv32i`, `a0-riscv32im`), the Start dumps (`start/{i,im,imf}`), original reports (`a0-{i,im}`, `base-riscv32{i,im}`, `base-imf`) and mapping controls (`a0-new-{i,im}`, `maponly-{i,im}`, `newmap-start-f`). Start has no independent Git revision. Preserve those ignored snapshots to repeat that comparison. Generate A0 dumps from the archived revision with `mill --no-server nzea_cli.runMain nzea_cli.Main --target core --isa riscv32i --flow yosys` and its IM equivalent. To measure a saved dump, set the appropriate `CLK_FREQ_MHZ` and run `nu synth/flow/synth.nu "$dump" "$out"` then `nu synth/flow/sta.nu "$out"`. For the original mapping, export `ABC_SCRIPT="+strash;dch;map -B 0.9;topo;stime -c;buffer -c -N 24;upsize -c;dnsize -c;stime,-p;print_stats -m"` before synthesis. Unset it for the mapping controls and final results.

`build/ghz/count.sv` and `count.log` record the six issue runs. The bench uses `issue_order.sv` with `IU=102`, `DU=6`, `HAS_M=0` or `1` and `WORDS` from `build/control/issue-riscv32{i,im}/code.hex`. Count each `resetN && commit` and sample `cycle + 1` on the MMIO commit. For A0 compatibility the bench checks store-tag stability only while ACKs are outstanding and omits redirect probes in unused call/IRQ tests. The normal matrix retains all checks. With drain included the original harness reports 55 / 57 / 57 cycles for I and 104 / 98 / 98 for IM. Raw control outputs and traces are under `build/control/{a0,im,ghz-im,f,ghz-f}/`. Run `A0_RTL=build/ghz/a0-riscv32im just test-control` to include A0.

## Current pipeline

- [Core](../nzea_core/src/Core.scala) exposes instruction and data buses, interrupts, commit and trap traces. [NzeaCore](../nzea_top/src/NzeaCore.scala) owns the simulation bridges. The integer matrix is RV32I, RV32IM, RV64I and RV64IM, with sequential fetch or bimodal prediction and None, Commit or Execute bypass. RV32IMF adds a serialized FP32 path and a retirement trace. These tests do not establish ISA conformance.
- Front decodes the IFU response combinationally into Middle’s ID/IS register. The instruction bus response buffer absorbs backpressure. The IFU sends PC, prediction, fall-through, PHT count and epoch with each request. It increments the current PC in parallel with branch resolution. A redirect changes epoch and drops younger fetch metadata. IDU validates instruction patterns and operation windows against [CorePlan](../nzea_core/src/back/uop/CorePlan.scala) before lowering.
- Middle owns ID/IS, EX/WB and the architectural GPR and CSR files. ISU reads four operands before issue. The execute slot takes priority over the completion queue (CQ). For each nonzero GPR only its youngest queued writer can forward or block a read. A new write hides older offers while preserving every retirement record. A late result can complete a hidden entry without making it visible again. A read waits when the selected producer cannot forward under the configured bypass policy. CSR accesses still wait for older writes to the same CSR.
- Back owns IS/EX and accepts one instruction at a time in program order. With `lsqDepth=0` it holds the slot until completion. A power of two of at least two builds the CQ for **all** instructions. A full CQ can replace a retiring head in the same cycle. Only the oldest completed entry can retire.
- In queued M configurations, MUL and DIV reserve a CQ slot at launch. MUL can start every cycle and returns three edges after acceptance. DIV retains its operands. A coincident MUL wins the shared result port; DIV holds its result and refuses a new start until served. A retirement flush kills both units and pending results. I-only designs omit both units; blocking designs omit the tagged result port.

## Recovery and memory ordering

[BRU](../nzea_core/src/back/int/Bru.scala) resolves once at the first execute cycle. JALR clears bit zero after addition. A misprediction clears the fetch buffer and ID/IS. The IFU suppresses a response on the redirect cycle and rejects stale epochs thereafter. The branch and all older CQ entries remain live, even when the queue is full. WB never redirects the same branch again. Timer interrupts and MRET redirect at retirement, outrank a simultaneous branch and also cancel IS/EX, CQ and long arithmetic. The architectural next PC is retained for interrupt EPC and tracing. Bimodal training is registered at resolution, not retirement; a later interrupt can still squash a trained instruction.

[MemPath](../nzea_core/src/back/mem/MemPath.scala) separates six-bit bus identity from CQ identity. Load tags 0–31 remain owned until the actual response, including after a squash. The next occupied tag stalls allocation rather than aliasing it. Store tag 32 cannot complete a load. Stores and MMIO wait for older CQ entries to leave; a pending MRET blocks all new requests. A store may retire at request acceptance. Every LiteBusRW transaction must receive exactly one response echoing its `user` and `id`, including stores on a bare Core. [DCache](../nzea_cache/src/DCache.scala) forwards actual downstream write acknowledgements and preserves a stalled load response. At 32 outstanding stores the Core stops issuing writes. Neither store credits nor load ownership are released on a flush. FENCE blocks younger issue until all earlier data responses arrive; it does not wait for physical device activity.

## Return prediction

`just dump --target core --isa riscv32im --flow yosys --bpu bimodal:64:16+ras:8` selects the [RAS](../nzea_core/src/front/ifu/bp/Ras.scala). Tile accepts the same override. Defaults remain `bimodal:64:4` without a stack. With a stack, a BTB pop bit shares its tag's read-first timing. Only a tagged pop with a nonempty stack overrides the ordinary prediction. An empty stack falls back to bimodal prediction. A full push replaces the oldest entry.

JAL/JALR writing `x1` or `x5` push the fall-through. JALR with a link base different from `rd` pops first, including coroutine transfers between link registers. The stack changes on the registered resolution event, not fetch. A normal redirect retains it; a retirement redirect clears it, including a simultaneous update. This avoids speculative checkpoints but cannot always predict a very short callee or consecutive returns in time. Simulation counters split resolutions and misses by conditional, plain JAL, plain JALR, call, return and coroutine.

## Local verification (2026-12-16)

`NZEA_FULL_MATRIX=1 just test nzea_core` passed 48 configurations (four ISAs × depths 0/4 × three bypass levels × two prediction modes), plus RV32IM at depths 2 and 8 and twelve predictor cases (62 total). The latter compare 64:16 with and without RAS(8) and exercise blocking RAS(1/3) on both XLENs. `ras_order.sv` checks wrap, overflow, underflow, replacement and clear priority against a reference stack. `ras_hints.S` checks JALR hints and `branch_irq.S` interrupts a live stack. [CoreSimTest](../nzea_core/test/src/CoreSimTest.scala) assembles ISA-specific ELF programs and uses Icarus on generated RTL. Selected configurations add focused checks for full CQ replacement, stale loads across tag wrap, coincident MUL/DIV results, cancellation, one-cycle reset and a vectored interrupt racing a jump.

`fence_order.S` holds off acknowledgements until 32 stores are outstanding, then checks a 33rd write and two loads separated by fences. RV32IM passed in 152 cycles with the test bus and 167 with the generated Tile DCache inserted. In `mem_order.S` an IRQ at cycle 160 and MRET at 169 leave a store outstanding; the last ACK arrives at 189 and FENCE retires at 192. `just test nzea_cache` checks hit/ACK arbitration, stalls, misses and uncached reads.

The `issue_order.S` testbench totals below include five cycles after the measurement boundary used for IPC. All runs use depth 4, Execute bypass and Bimodal(64, 4).

| ISA | Original | Tagged M units | Early redirect | Same-edge GPR reuse | Youngest GPR writer |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I | 55 | 62 | 60 | 57 | 54 |
| RV32IM | 104 | 103 | 101 | 98 | 95 |
| RV64I | 58 | 64 | 62 | 60 | 56 |
| RV64IM | 138 | 137 | 135 | 132 | 129 |

The last column retains the same store and MMIO irrevocability checks. See [GPR forwarding and issue throughput](#gpr-forwarding-and-issue-throughput) for the trace comparison.

`ras_calls.S`, RV32IM, depth 4, Execute bypass, unstalled instruction bus, 16 calls and 16 returns. Cells show **misses / lost execute cycles** from resolution to the next correct-path instruction (excluding the two endpoints). The original trace excludes younger wrong-path instructions. Only the last two rows isolate the RAS.

| Predictor | Call | Return | Conditional | Cycles |
| --- | ---: | ---: | ---: | ---: |
| Original 64:4, WB redirect | 10 / 70 | 13 / 91 | 3 / 21 | 326 |
| Early redirect 64:4 | 10 / 50 | 13 / 65 | 3 / 15 | 274 |
| Early redirect 64:16 | 6 / 30 | 10 / 50 | 3 / 15 | 239 |
| Early redirect 64:16 + RAS(8) | 6 / 30 | 2 / 10 | 3 / 15 | 199 |

`just sta --target core --isa riscv32im`, 2 ns constraint, icsprout55 H7CL typical corner:

| Design | Cell area | Setup slack (ns) | Hold slack (ns) |
| --- | ---: | ---: | ---: |
| Original | 60642.68 | 0.971 | 0.067 |
| Tagged M units | 60411.68 | 0.871 | 0.067 |
| Early redirect, parallel PC increment | 60409.44 | 0.662 | 0.067 |
| Store credits and FENCE | 60439.40 | 0.675 | 0.067 |
| Same-edge GPR reuse, default 64:4 | 60404.12 | 0.663 | 0.067 |
| 64:16 before same-edge GPR reuse | 66305.68 | 0.636 | 0.067 |
| 64:16 + RAS(8) before same-edge GPR reuse | 68631.64 | 0.614 | 0.067 |

For the matched predictor experiment, dump with `--bpu bimodal:64:16+ras:8 --outDir build/ras/on`, then run `nu synth/flow/synth.nu build/ras/on` and `nu synth/flow/sta.nu build/ras/on/synth`. Use `bimodal:64:16` and `build/ras/off` for the control.

Early redirect trades setup margin for fewer recovery cycles. See the matched control kernels below for the workload comparison. No power measurements are available.

`just sta --target tile` (RV32I) before → after write acknowledgements: whole-Tile area 1323047.56 → 1324051.36, core setup slack +0.175 → +0.324 ns, core hold +0.067 ns and RAM setup/hold +1.250/−0.205 ns. After same-edge reuse, area is 1323778.64 and core setup/hold is +0.232/+0.067 ns. The SRAM data-input hold violation persists (TNS −96.893 → −96.806 ns); the Tile is **not** timing-clean. Inspect `build/core/yosys/riscv32im/synth/NzeaCore.rpt`, `build/tile/yosys/riscv32i/synth/NzeaTile.rpt` and `synth_stat.txt` in each report directory.

## Roadmap measurements

### A0–A4 integer execution

The working tree is based on `ba5b4b699b5afa2b09e774b19e8d347ea3ad67db`. The original A0 dump predates the uncommitted pipeline changes. Preserve `build/a0/rv32im` for comparisons. `build/a0/core-matrix.log` and `build/a0/a1-matrix.log` record the initial matrix and the plan migration. The 62-case matrix above predates the optional F path. The final CQ4 runs checked the actual `.text` words of all four `issue_order` ELFs, including four M instructions only on IM, ADDW only on RV64 and no compressed words. They reproduced 57, 98, 60 and 132 cycles respectively. Per-ISA ELF hashes and logs are in `build/control/issue-riscv*/`.

`just test-match nzea_core ConfigTest` passed 11 tests and `just test-match nzea_core DecodeTest` passed 15. CorePlan resolves the ISA-specific op windows and unit timings. CompletionPlan rejects illegal depths and sizes the ring tags and forwarding columns. The decode checks reject overlap and missing implementations. Generated I/IM designs omit the F unit and trace, I omits MUL/DIV, and depth zero omits the CQ. The original and current RV32IM `Idu.sv` files are byte-identical (SHA-256 `2256af0d917d11aa0e0c8a7b85244a584c5bd00be9bc4ba5d7985346bf3ea3ba`).

The A2 tests above require one response per accepted write as well as per read. The external subject shims and remu DPI bridge use `BusDpiDevice` for this contract. Bare Core integrations must also echo user and id. The remu RV32IM `microbench [test]` run passed all ten cases with `backend=nzea difftest=remu`. A full `robot_ik` run was stopped at tick 400 of 1100 and contributes no result.

`long_result.sv` launches three consecutive multiplies (II 1), checks a held DIV losing arbitration and exercises kills. The A3 limiting path runs from a registered partial product row to the product register (`build/a3/NzeaCore.rpt`). With early recovery and same-edge reuse the critical path moved to the fetch address and BTB read PC (`build/ghz/base-riscv32im/NzeaCore.rpt` at 1 ns). See the area and slack table above.

### A0, A4 and A5 matched control kernels

`just test-control` builds both ISAs and compares the emitted output words against a host build. `A0_RTL=build/a0/rv32im CONTROL_RAS=1 just test-control` includes the saved WB-redirect Core and six predictor variants. Omit `A0_RTL` when the archived dump is unavailable. Logs, disassembly, hashes, execute and commit traces, raw windows and floor(log2(cycles)) histograms are under `build/control/` and `summary.json`. Verilator drives the Yosys Core with separate one-cycle instruction and data responses, no caches, the existing two-entry fetch skid buffer, CQ4 and Execute bypass. Timing uses accepted writes to the BenchTimer start and stop addresses. Each simulation has a five-second wall limit.

[step.cpp](../crates/nzea/core/tests/control/step.cpp) uses four inputs from the historical FOC loop and four fixed tool positions for the robot contact, sensor lag and displacement calculation. The first step of each kernel warms up the machine. The FOC window omits input generation and checksum. Both builds retain the FOC square root iteration and use 14 Newton iterations for the contact radius in place of the robot library square root. This sample excludes IK, world simulation and physical I/O. Its cycle counts have different boundaries from the historical whole programs.

Clang 21.1.8 uses `-O2 -ffp-contract=off -ffreestanding -fno-exceptions -fno-rtti -mno-relax`, with rust-lld and the project shell's RV32IM compiler builtins. The host uses g++ with contraction off. All 56 output words matched bit for bit in all six runs. The RV32IM runs have identical 42,925-row traces including 1,428 M instructions. Trace fields are next PC, GPR destination and effective data, MMIO and qualified CSR writes, from reset to finisher acceptance. RV32IMF retired 1,461 instructions including 1,080 F instructions. These are local comparisons with no remu difftest.

| Artifact | SHA-256 |
| --- | --- |
| RV32IM / ilp32 ELF | `786c4a4120b7494ea4ecde690e8838d5b26f7caa0bcfa85c87bbe78611c27a3e` |
| RV32IMF / ilp32f ELF | `5d163844eb161d426427c603a5161fddd0d2fd5e23fad42f046151372b20a7c3` |
| All five IM traces | `768cb680e829f471f9ae2d385778765767d96b84ed4fa6b9242336907e9ab22e` |

| Core and predictor | FOC cycles after warmup | Contact cycles after warmup | Whole run cycles |
| --- | --- | --- | ---: |
| A0 IM 64/4 | 12168, 12359, 12356 | 8836, 9293, 9732 | 85044 |
| IM 64/4 | 10979, 11188, 11183 | 8186, 8628, 9035 | 77480 |
| IM 64/16 | 10409, 10568, 10603 | 7811, 8223, 8595 | 73425 |
| IM 64/16 + RAS8 | 10264, 10448, 10483 | 7751, 8173, 8520 | 72561 |
| IM 128/16 + RAS8 | 10269, 10453, 10493 | 7766, 8168, 8510 | 72591 |
| IMF 64/4 | 1631, 1633, 1631 | 1365, 1365, 1418 | 12787 |

Whole-run branch losses pair each retired instruction with its first execute cycle and count intervening cycles before its correct successor executes. The cells give misses / intervening cycles. No coroutine occurred in this sample. The larger PHT added 30 cycles in total. Keep the original defaults.

| IM predictor | Conditional | Plain JAL | Plain JALR | Call | Return |
| --- | ---: | ---: | ---: | ---: | ---: |
| A0 64/4 | 3031 / 21278 | 193 / 1351 | 629 / 4403 | 762 / 5381 | 761 / 5347 |
| 64/4 | 3034 / 15170 | 193 / 965 | 629 / 3145 | 762 / 3810 | 761 / 3805 |
| 64/16 | 2440 / 12200 | 167 / 835 | 438 / 2190 | 762 / 3810 | 761 / 3805 |
| 64/16 + RAS8 | 2440 / 12200 | 167 / 835 | 438 / 2190 | 762 / 3810 | 588 / 2940 |
| 128/16 + RAS8 | 2448 / 12240 | 164 / 820 | 439 / 2195 | 762 / 3810 | 588 / 2940 |

### A5 floating point

`crates/nzea/core/tests/fp32/check.nu` has a standalone HardFloat probe with SoftFloat comparison. The recorded run passed 62,336 vectors and synthesized through the repository Yosys flow. The current standalone probe in `build/fp32/synth/` uses the classic mapping. Its area is 19,709.76 and setup/hold slack is −0.070/+0.072 ns at 2 ns (482.989 MHz equivalent). The earlier staged probe had area 19,950 and slack −0.324/+0.078 ns at 2 ns. Keep two other runs separate. The earlier registered implementation (`registered.rpt` and `registered-stat.txt`) has area 18,095 and setup slack −3.911 ns. The alternate mapping (`remap/`) has area 22,554.28 and slack −0.193/+0.081 ns at 2 ns. A standalone CVFPU probe used official `openhwfoundation/cvfpu` develop commit `e02e0ad8d9871d0ac3ba032151d9049141a2ea27` with `common_cells` 1.40.0. It provides the `RV32F` feature set, selectable `TH32` divider and valid/ready interface. The project Yosys 0.68 flow rejects `fpnew_pkg.sv` at line 50 (`unexpected '['`), before elaboration. This candidate therefore fails the current synthesis-flow gate. The probe and dependency were kept in `/tmp`.

`just test-fp32` uses SHA-256 pinned Berkeley HardFloat Release 1 and SoftFloat 3e. The generator caches the archives under `build/fp32/` and extracts them in a temporary directory. The probe tests five rounding modes, exceptional values, subnormals, conversions, comparisons, fused operations, stalled returns and cancellation. Only the imported vendor source has Verilator width diagnostics disabled.

The RV32IMF front end adds 26 decode rows. [FpIssue](../crates/nzea/core/src/fp/FpIssue.sv) waits for older instructions to retire and holds one reservation through writeback. Arithmetic, FLW/FSW and FP CSR accesses share this serialization point. Only retirement updates the 32 × 32 FPR file, FCSR, accrued flags and FS dirty state. GPR x0 stays hardwired and FPR f0 is writable. The FP trace reports the destination, write enable, data, post-retirement FCSR and dirty event. Disabled FS and reserved rounding modes take a synchronous illegal-instruction trap.

`just test-fp-retire` checks 43 ordered FP events, four illegal-instruction traps, wrong-path suppression and a timer interrupt coincident with FDIV retirement. The handler reads f25 before MRET and the resumed code reads accumulated flags. The ELF (`5ac269087aa55cb3aed56a86bd710ad8c80698e001802d3db8d7f0dfb3e091f1`) took 1,614 cycles on the cacheless TCM Tile with CQ4 and 1,613 with depth zero and 64/16 + RAS8. The Verilator Core with counters also passed lint. External F difftest support was not assumed.

Before the [Core timing work](#core-timing-at-1-ghz), the integrated RV32IMF Core occupied 93,497.60 area units. At 2 ns, setup/hold slack was −0.427/+0.067 ns with the worst path from FP operand A bit 12 to encoded result bit 27. At the assumed 50 MHz the slowest measured IMF FOC calculation takes 32.66 µs. It leaves 867 cycles of the illustrative 20 kHz period before I/O and scheduling costs.

### A6 local memory experiment

Run `just test-tcm` in the development shell. The Yosys-shape RV32I Tile at working tree base `ba5b4b69` uses 50 MHz, CQ4, execute bypass, bimodal 64/4 and synchronous platform RAM with its clock tied to the core. Results are from Icarus with self-checks, without difftest. The script archives disassembly, ELF hashes and per-mode logs under `build/tcm/{check,direct}/`. The assembly builder uses Clang with `-march=rv32i -mabi=ilp32 -mno-relax` and rust-lld. The same step ELF (`ea0696f94b354fd6e9d1d941f7d9302b3e511d91eeb75bd81c3034fe3ba33198`) runs in every placement.

`--tcm true` adds two unified, single-port, byte-writable banks. ITCM covers [0x20000000, 0x20008000) and DTCM covers [0x20008000, 0x2000c000). Both masters can access either bank via round-robin arbitration. Each bank accepts one request per available response slot, with a registered response and echoed tag. Reset invalidates the response and leaves storage untouched. Software copies code from boot RAM, initializes data, drains writes with FENCE and enters a previously unfetched destination. Live code patching and FENCE.I are outside this test. Local windows use the uncached single-beat path and never allocate refill lines. The cache controllers still impose overhead. UART and I2C windows conservatively carry the read-side-effect attribute. Both device classes are MMIO in the trace.

Each step calls a copied loop with three dependent read/increment/write groups and a fence. Data advances from 7 to 61 over nine calls. The table separates the first call from the following eight BenchTimer windows. Bins are floor(log2(cycles)). Conflicts count cycles of simultaneous I/D requests to ITCM across all nine windows.

| Caches | Code / data | First | Min | Max | Sum | Bin counts | Conflicts |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: |
| Default | RAM / RAM | 283 | 55 | 75 | 466 | 5×7, 6×1 | 0 |
| Default | ITCM / DTCM | 155 | 113 | 123 | 914 | 6×8 | 0 |
| Default | ITCM / ITCM | 155 | 113 | 123 | 914 | 6×8 | 0 |
| Off | RAM / RAM | 231 | 220 | 231 | 1771 | 7×8 | 0 |
| Off | ITCM / DTCM | 62 | 48 | 62 | 398 | 5×8 | 0 |
| Off | ITCM / ITCM | 64 | 49 | 64 | 407 | 5×7, 6×1 | 72 |

The first call includes cold instruction fetch. The data word was initialized before timing. These measurements use the platform RAM model and do not bound DDR interference. The best warm cache hit path beats the uncached single-beat path with caches enabled. Keep TCM opt-in. The IM and IMF control ELFs have 29,280 and 2,200 bytes of text, 1,028 and 1,116 bytes of read-only data, and 48 bytes of initialized data each. IM also has 744 bytes of unwind tables. The deepest observed stack stores were 132 and 60 bytes below the initial stack pointer. These small programs fit the proposed banks. They do not establish the maximum stack or full application footprint.

For the cacheless Tile, run `nu synth/flow/synth.nu --target tile build/tcm/direct` and `nu synth/flow/sta.nu --target tile build/tcm/direct/synth` after the test. The resulting `synth_stat.txt` and `NzeaTile.rpt` give area 1025037.38 including six 8192 × 32 SRAM macros, four for platform RAM and one for each local bank. Half of the DTCM macro is unused. Core setup/hold slack is −0.917/−0.199 ns at 2 ns. The limiting setup path runs from DTCM Q[16] to a crossbar response register. RAM slack is +1.250/−0.205 ns. Cached TCM synthesis reached the 60-second limit during ABC and yielded no timing result. Neither the area difference from the cached baseline nor the timing difference isolates TCM cost.

### A7 interrupt response

The same recipe runs `tcm_irq.S` (SHA-256 `dfb9e942d611810bdc7754bc19e3b473a5d0df3d692de81c98efa4dce85ba930`). Each run arms eight CLINT interrupts 38 through 45 ticks after reading mtime at 10 MHz. A load loop supplies interference. The monitor checks cause, handler address, increment, MRET destination and completion count. Times run from the rising MTIP edge to retirement of the indicated instruction. Resume counts cycles after MRET to the next normal retirement.

| Caches | Code / data | Trap | First handler | MRET | Resume | Same-bank request cycles |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Default | RAM / RAM | 0–18 | 10–42 | 20–75 | 9–13 | 0 |
| Default | ITCM / DTCM | 0–14 | 31–45 | 55–69 | 32–41 | 0 |
| Default | ITCM / ITCM | 0–14 | 31–45 | 55–69 | 32–41 | 0 |
| Off | RAM / RAM | 0–29 | 23–54 | 56–87 | 22–41 | 0 |
| Off | ITCM / DTCM | 0–2 | 10–13 | 17–20 | 10–13 | 0 |
| Off | ITCM / ITCM | 0–3 | 10–14 | 17–21 | 10–13 | 223 |

All 48 events returned. These are observations, with no WCET guarantee.

### A7 control-device traffic

`just test-arm-io` runs two single-frame traces with the generated Verilator Tile, actual 400 kHz I2C masters, CLINT and DTCM. The 50 MHz RV32I configuration has both caches off and fetches from bridge RAM. The fixture supplies deterministic range and waypoint words at the DPI boundary and checks every address, data word, byte mask and count. The program follows the register sequence in remu's `robot_arm/src/main.rs` and embedded HAL. It copies every eighth range to a target to check the data path. It omits perception, IK, telemetry and MuJoCo world simulation. The ELF hash is `ed9112c74710013ba5ddbf914738928fdc5c6c9917a91dbe3be5e89955de7d98`. Logs are in `build/tcm/arm/arm_io-{0,8}.log`.

| Waypoints | SEQ request to COMMIT | First range sample to COMMIT | Last range sample to COMMIT | Margin at 16 ms | Misses |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 608236 | 588034 | 67559 | +191764 | 0/1 |
| 8 | 813364 | 588034 | 67559 | −13364 | 1/1 |

The application defines `TICK_MS = 16` in `remu_app/bins/robot_arm/src/main.rs`. At 50 MHz that allows 800,000 cycles per frame. The controller reads 64 ranges from the default scan model and publishes seven joint targets plus a gripper target followed by ARM COMMIT. The model refreshes the scan on demand after a commit. No motor PWM latch is exposed by this device contract.

Sample is the scan DPI read at the I2C turnaround. The first range load retired 4,630 cycles after sampling. Its first DTCM reload for output retired at +525,146 cycles after collecting the full scan. Output is the ARM COMMIT write at the far end. The measured interval starts at the first accepted motion SEQ request. A timer event during that read took 7,774 cycles to trap and 7,795 to first handler retirement in both cases. An irrevocable transfer defers the interrupt. The 8-point case already exceeds the period by 267.28 µs. The 0-point headroom excludes control computation. External response stalls, clock-domain delays, interrupts at other phases and application execution still have no proven bound.

The original combinational I2C read invoked the DPI function 125 times during one address ACK. This could relatch a motion command inside a single frame. A registered call one edge before the data phase reduced this to one call per transaction. The replay rejects repeated reads.

## 基线测量（2026-09-29）

- riscv32i / icsprout55 H7CL tt / 2 ns 约束：面积 21164.64，最差路径 **1.136 ns**（IS 拍自己的 `pc+4` 键：
  `dec.pc → +4 → isex_pc_plus4`；提交 `next_pc` 那端 1.137 ns 紧随其后，锥只剩 op 译码 → BRU 目标基址 mux →
  分支目标加法器），等价 ~848 MHz，slack 0.820 ns；riscv64i：面积 42317.52，最差路径 1.323 ns
  （~730 MHz 等价，slack 0.630 ns）。flop 数 1732（32i）/ 3342（64i）：位总数不变，多出的两个是
  `pc_plus4[1:0] ≡ pc[1:0]` 的合并在寄存器载荷重组后没再被 yosys 合并（两个重复 DFF）。
- 逐点对照（同一流程复测，riscv32i 最差路径）：1.190（重构前）→ 1.205（流水级显式化）→ 1.137（`pc_plus4`）
  → 1.128（ISU 抽取）→ **1.136**（两级寄存器归 Middle）；riscv64i：1.285 → 1.427 → 1.410 → 1.321 → **1.323**。
  各步 ±0.1 ns 量级的跳变都是 yosys-sta 对（逻辑等价的）网表做的映射/驱动选择差异，不是逻辑变化。
- IPC（microbench `test`）：riscv32im 0.3412 / riscv32i 0.3711 / riscv64im 0.3332（差异来自相邻依赖对多等一拍）。
  确定性探针 `crates/nzea/core/tests/asm/branch_loop.S`（32 迭代的 taken 回边 + 一次 load/store）：463 拍 / 167 条 /
  ipc 0.3607，改动前后逐拍一致。
- difftest：remu `--platform nzea --sim-opt target=core`，microbench `test` 10/10（32i / 32im / 64im），
  CSR 读写汇编回归 32im / 64im 通过。
- 前递网络（2026-09-30）：`Commit` 档 32i 1.154 ns（~837 MHz）/ 64i 1.353 ns（~715 MHz），面积 21105.28 / 41964.72，
  与重构前的差在 ±0.03 ns 映射噪声带内；`Execute` 档 32i 1.211 ns（~797 MHz）/ 64i 1.450 ns（~669 MHz），面积
  21268.80 / 42276.36，微基准 IPC 0.3429（与内联实现逐拍一致，difftest 全过）。
- 源清单 + 读单元（2026-09-30，同日）：源的集合改为档位前缀的 `Seq[ForwardSource]`（`forwardRead` 归约），`Arf` 去写穿透，
  `Isu` 的读与等待拆到 `OperandRead` 单元（`Isu` 只剩 uop 组装）。`Commit` 档 32i 1.134 ns（~851 MHz）/ 64i 1.336 ns
  （~724 MHz），面积 21044.52 / 41833.96（较上一步 -0.3%）；`Execute` 档微基准 IPC 0.3429，difftest 全过；
  `branch_loop` 与基线逐拍一致（463/167/0.3607）。
- 预测随取指（2026-09-30，同日）：`pc_plus4` 退役，改由取指产出 `next_pc`（`IbusUser` = {pc, next_pc, epoch}，请求携带、
  响应回送；`Isu` 的 `pc+4` 加法器下线）。行为逐拍不变：`dep_chain` 138/133（Execute + 弹性桥基线的同值）、
  `branch_loop` 391/167 与改动前网表逐拍一致（用旧网表 .so 复跑核对；此前记录的 463 是弹性取指桥落地之前的值），
  microbench `test` 32im 0.4142 / 64im 0.4100，difftest 全过。STA：32i 最差 1.181 ns（取指回路 `pc → +4 → mux → pc`，
  别名到 `ibus_req_bits_addr` 端口寄存器；上一步的最差键是 IS 拍 `pc+4` 1.156，已随加法器消失），面积 21535.08（+0.57%）；
  64i 最差 1.359 ns（`src_b/c` 1.415 → 1.359），面积 43078.28（+1.54%）；flop 32i 1732 → 1796（+64，均为 ifid/idis
  携带 `next_pc`）。
