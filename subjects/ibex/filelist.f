# Ibex's published sources plus the prims it instantiates, in compile order
# (packages first), and the subject's own adapter. `just subject ibex` copies
# these into one flat directory together with the shared boundary RTL.

shim.sv

ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_mubi_pkg.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_cipher_pkg.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_count_pkg.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_pkg.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_util_pkg.sv
ibex/vendor/lowrisc_ip/ip/prim_generic/rtl/prim_ram_1p_pkg.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_assert.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_assert_dummy_macros.svh
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_assert_sec_cm.svh
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_flop_macros.sv
ibex/vendor/lowrisc_ip/dv/sv/dv_utils/dv_fcov_macros.svh
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_fifo_assert.svh
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_util_get_scramble_params.svh
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_util_memload.svh

ibex/rtl/ibex_cheriot_pkg.sv
ibex/rtl/ibex_pkg.sv
ibex/rtl/ibex_alu.sv
ibex/rtl/ibex_compressed_decoder.sv
ibex/rtl/ibex_controller.sv
ibex/rtl/ibex_counter.sv
ibex/rtl/ibex_cs_registers.sv
ibex/rtl/ibex_decoder.sv
ibex/rtl/ibex_ex_block.sv
ibex/rtl/ibex_id_stage.sv
ibex/rtl/ibex_if_stage.sv
ibex/rtl/ibex_load_store_unit.sv
ibex/rtl/ibex_multdiv_slow.sv
ibex/rtl/ibex_multdiv_fast.sv
ibex/rtl/ibex_prefetch_buffer.sv
ibex/rtl/ibex_fetch_fifo.sv
ibex/rtl/ibex_register_file_ff.sv
ibex/rtl/ibex_csr.sv
ibex/rtl/ibex_pmp.sv
ibex/rtl/ibex_dummy_instr.sv
ibex/rtl/ibex_wb_stage.sv
ibex/rtl/ibex_branch_predict.sv
ibex/rtl/ibex_cheriot_ex.sv
ibex/rtl/ibex_trvk.sv
ibex/rtl/ibex_lockstep.sv
ibex/rtl/ibex_core.sv
ibex/rtl/ibex_top.sv

ibex/vendor/lowrisc_ip/ip/prim_generic/rtl/prim_buf.sv
ibex/vendor/lowrisc_ip/ip/prim_generic/rtl/prim_clock_gating.sv
ibex/vendor/lowrisc_ip/ip/prim_generic/rtl/prim_clock_mux2.sv
ibex/vendor/lowrisc_ip/ip/prim_generic/rtl/prim_flop.sv
ibex/vendor/lowrisc_ip/ip/prim_generic/rtl/prim_ram_1p.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_count.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_fifo_sync.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_lfsr.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_ram_1p_scr.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_inv_28_22_enc.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_inv_28_22_dec.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_inv_39_32_enc.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_inv_39_32_dec.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_inv_64_57_enc.sv
ibex/vendor/lowrisc_ip/ip/prim/rtl/prim_secded_inv_64_57_dec.sv
