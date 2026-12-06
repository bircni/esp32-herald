//! Works out the version the hub reports (see the `version` crate).

fn main() {
    version::emit(env!("CARGO_PKG_VERSION"));
}
