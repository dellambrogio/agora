//! Persona pictures (PNG bytes from the core) as libadwaita avatars; initials when there is none.

use gtk::{gdk, glib};

pub fn texture(png: &[u8]) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(png)).ok()
}

/// An avatar showing `png` if given, else `name`'s initials.
pub fn avatar(name: &str, png: Option<&[u8]>, size: i32) -> adw::Avatar {
    let a = adw::Avatar::builder().text(name).show_initials(true).size(size).build();
    set(&a, png);
    a
}

pub fn set(a: &adw::Avatar, png: Option<&[u8]>) {
    a.set_custom_image(png.and_then(texture).as_ref());
}
