use super::{LiteBusPort, LiteBusRoToRw, LiteBusUserWiden};
use nzea::{Adapter, Endpoint, Endpoints, Generator};

pub struct RoToRw;
pub struct WidenUser;

#[track_caller]
fn instantiate<'a, G: Generator>(generator: G, source: LiteBusPort<'a>, suffix: &str) -> G::Io<'a> {
    let c = source.value().circuit();
    match source.value().root_name() {
        Some(name) => {
            generator.instantiate_named(c, &c.unique_instance_name(&format!("{name}{suffix}")))
        }
        None => generator.instantiate(c),
    }
}

impl<'a> Adapter<LiteBusPort<'a>> for RoToRw {
    fn adapt(self, input: LiteBusPort<'a>, ends: &Endpoints<LiteBusPort<'a>>) -> LiteBusPort<'a> {
        let shape = input.shape();
        assert!(!shape.writable, "RoToRw requires a read-only input");
        assert_eq!(
            shape.addr_width, shape.width,
            "RoToRw requires equal address and data widths"
        );
        let io = instantiate(
            LiteBusRoToRw::new(shape.width, shape.user_width, shape.id_width),
            ends.source,
            "",
        );
        input.to(io.ro);
        io.rw
    }
}

impl<'a> Adapter<LiteBusPort<'a>> for WidenUser {
    fn adapt(self, input: LiteBusPort<'a>, ends: &Endpoints<LiteBusPort<'a>>) -> LiteBusPort<'a> {
        let shape = input.shape();
        assert!(shape.writable, "WidenUser requires a writable input");
        assert_eq!(
            shape.addr_width, shape.width,
            "WidenUser requires equal address and data widths"
        );
        let io = instantiate(
            LiteBusUserWiden::new(
                shape.width,
                shape.user_width,
                ends.target.req_user().width(),
                shape.id_width,
            ),
            ends.source,
            "Wide",
        );
        input.to(io.narrow);
        io.wide
    }
}
