use crate::fabric::LiteBusShape;
use nzea::Type;

pub fn lite_bus(w: u32, user: u32, id: u32, writable: bool) -> Type {
    lite_bus_with_data(w, w, user, id, writable)
}

pub fn lite_bus_with_data(addr: u32, w: u32, user: u32, id: u32, writable: bool) -> Type {
    LiteBusShape::with_data(addr, w, user, id, writable).ty()
}

pub fn ibus(w: u32) -> Type {
    LiteBusShape::ibus(w).ty()
}

pub fn dbus(w: u32) -> Type {
    LiteBusShape::dbus(w).ty()
}
