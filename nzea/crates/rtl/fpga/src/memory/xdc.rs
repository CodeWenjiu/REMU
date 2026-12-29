use super::cdc;
use crate::XdcRegistry;
use crate::ip::clocking_wizard::scala_double_string;

const OWNER: &str = "busCdc";
const DDR_LOAD_MHZ: f64 = 200.0;

pub(super) fn register(
    registry: &mut XdcRegistry,
    sync_stages: u32,
    independent_core_mhz: Option<f64>,
) {
    registry.on_emit(OWNER, text(sync_stages, independent_core_mhz));
}

pub(super) fn text(sync_stages: u32, independent_core_mhz: Option<f64>) -> String {
    let edges = cdc::payload_edges(sync_stages);
    let payload = match independent_core_mhz {
        Some(core_mhz) => {
            let req = (edges - 1) as f64 * 1000.0 / DDR_LOAD_MHZ;
            let resp = (edges - 1) as f64 * 1000.0 / core_mhz;
            format!(
                "set_max_delay {} -datapath_only -from [get_cells -hierarchical {{*{}_*reg*}}] -to [get_cells -hierarchical {{*{}_*reg*}}]\n\
                 set_max_delay {} -datapath_only -from [get_cells -hierarchical {{*{}_*reg*}}] -to [get_cells -hierarchical {{*{}_*reg*}}]\n",
                scala_double_string(req),
                cdc::NEAR_REQ_PAYLOAD,
                cdc::FAR_REQ_HELD,
                scala_double_string(resp),
                cdc::FAR_RESP_HELD,
                cdc::NEAR_RESP_HELD,
            )
        }
        None => format!(
            "set_multicycle_path {} -setup -end -from [get_cells -hierarchical {{*{}_*reg*}}] -to [get_cells -hierarchical {{*{}_*reg*}}]\n\
             set_multicycle_path {} -hold -end -from [get_cells -hierarchical {{*{}_*reg*}}] -to [get_cells -hierarchical {{*{}_*reg*}}]\n\
             set_multicycle_path {} -setup -end -from [get_cells -hierarchical {{*{}_*reg*}}] -to [get_cells -hierarchical {{*{}_*reg*}}]\n\
             set_multicycle_path {} -hold -end -from [get_cells -hierarchical {{*{}_*reg*}}] -to [get_cells -hierarchical {{*{}_*reg*}}]\n",
            edges,
            cdc::NEAR_REQ_PAYLOAD,
            cdc::FAR_REQ_HELD,
            edges - 1,
            cdc::NEAR_REQ_PAYLOAD,
            cdc::FAR_REQ_HELD,
            edges,
            cdc::FAR_RESP_HELD,
            cdc::NEAR_RESP_HELD,
            edges - 1,
            cdc::FAR_RESP_HELD,
            cdc::NEAR_RESP_HELD,
        ),
    };
    format!(
        "# LiteBusCdc holds each payload stable until the receiver sees the synchronized toggle.\n\
         # Bound the payload delay; only the toggle paths into the synchronizers are false paths.\n\
         {payload}# The reg* suffix includes replicated toggle registers, not the *_i_* logic driving them.\n\
         set_property ASYNC_REG TRUE [get_cells -hierarchical {{*{}*_reg* *{}*_reg*}}]\n\
         set_false_path -from [get_cells -hierarchical {{*{}_reg*}}] -to [get_cells -hierarchical {{*{}*}}]\n\
         set_false_path -from [get_cells -hierarchical {{*{}_reg*}}] -to [get_cells -hierarchical {{*{}*}}]\n",
        cdc::FAR_REQ_SYNC,
        cdc::NEAR_RESP_SYNC,
        cdc::NEAR_REQ_TOGGLE,
        cdc::FAR_REQ_SYNC,
        cdc::FAR_RESP_TOGGLE,
        cdc::NEAR_RESP_SYNC,
    )
}
