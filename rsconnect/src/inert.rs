pub trait TypeIdentity<'a> {
    type This: ?Sized;
}

impl<'a, T: ?Sized> TypeIdentity<'a> for T {
    type This = T;
}
