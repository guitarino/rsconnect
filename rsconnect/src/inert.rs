pub trait TypeIdentity<'a> {
    type This: ?Sized;
}

impl<'a, T: ?Sized> TypeIdentity<'a> for T {
    type This = T;
}

pub trait InertSync<Inert> {
    fn sync_from(&mut self, inert_object: &Inert);
    fn sync_to(&self, inert_object: &mut Inert);
}
