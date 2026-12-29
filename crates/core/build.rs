// New files in embedded folders have to trigger a rebuild.
fn main() { println!("cargo:rerun-if-changed=../../library") }
