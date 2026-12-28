use nzea::{
    Field,
    Type::{self, Bool, Bundle, UInt},
    decoupled,
};

pub fn fields<const N: usize>(members: [(&str, Type); N]) -> Type {
    Bundle(
        members
            .into_iter()
            .map(|(name, ty)| Field::aligned(name, ty))
            .collect(),
    )
}

pub fn lite_bus(w: u32, user: u32, id: u32, writable: bool) -> Type {
    lite_bus_with_data(w, w, user, id, writable)
}

pub fn lite_bus_with_data(addr: u32, w: u32, user: u32, id: u32, writable: bool) -> Type {
    assert!(addr > 0 && w >= 8 && w.is_multiple_of(8) && user > 0 && id > 0);
    let mut req = vec![Field::aligned("addr", UInt(addr))];
    if writable {
        req.extend([
            Field::aligned("wdata", UInt(w)),
            Field::aligned("wen", Bool),
            Field::aligned("wstrb", UInt(w / 8)),
        ]);
    }
    req.extend([
        Field::aligned("user", UInt(user)),
        Field::aligned("id", UInt(id)),
    ]);
    let resp = fields([("data", UInt(w)), ("user", UInt(user)), ("id", UInt(id))]);
    Bundle(vec![
        Field::aligned("req", decoupled(Bundle(req))),
        Field::flipped("resp", decoupled(resp)),
    ])
}

pub fn ibus(w: u32) -> Type {
    lite_bus(w, 4, 1, false)
}
pub fn dbus(w: u32) -> Type {
    lite_bus(w, 6, 1, true)
}
