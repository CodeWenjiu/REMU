use crate::{BundleView, Value};

pub trait Nexus<'a> {
    fn input(&self, name: &str) -> Option<Value<'a>>;
    fn output(&self, name: &str) -> Option<Value<'a>>;
}

pub trait Endpoint: Copy {
    #[track_caller]
    fn to(self, target: Self);

    fn via<A: Adapter<Self>>(self, adapter: A) -> Link<Self, A> {
        Link(self, adapter)
    }
}

impl Endpoint for Value<'_> {
    fn to(self, target: Self) {
        target.connect(self);
    }
}

impl<T: Copy> Endpoint for BundleView<'_, T> {
    fn to(self, target: Self) {
        target.connect(self);
    }
}

impl<E: Endpoint> Endpoint for Option<E> {
    fn to(self, target: Self) {
        match (self, target) {
            (Some(source), Some(target)) => source.to(target),
            (None, None) => {}
            (None, Some(_)) => panic!("optional link is missing its source"),
            (Some(_), None) => panic!("optional link is missing its target"),
        }
    }
}

pub struct Endpoints<E> {
    pub source: E,
    pub target: E,
}

pub trait Adapter<E: Endpoint>: Sized {
    #[track_caller]
    fn adapt(self, input: E, ends: &Endpoints<E>) -> E;

    #[track_caller]
    fn connect(self, input: E, ends: &Endpoints<E>) {
        self.adapt(input, ends).to(ends.target);
    }
}

#[must_use = "finish the link with .to(target) to connect the hardware"]
pub struct Link<E, A>(E, A);

impl<E: Endpoint, A: Adapter<E>> Link<E, A> {
    pub fn via<B: Adapter<E>>(self, next: B) -> Link<E, impl Adapter<E>> {
        Link(self.0, Then(self.1, next))
    }

    #[track_caller]
    pub fn to(self, target: E) {
        self.1.connect(
            self.0,
            &Endpoints {
                source: self.0,
                target,
            },
        );
    }
}

struct Then<A, B>(A, B);

impl<E: Endpoint, A: Adapter<E>, B: Adapter<E>> Adapter<E> for Then<A, B> {
    fn adapt(self, input: E, ends: &Endpoints<E>) -> E {
        self.1.adapt(self.0.adapt(input, ends), ends)
    }

    fn connect(self, input: E, ends: &Endpoints<E>) {
        self.1.connect(self.0.adapt(input, ends), ends);
    }
}
