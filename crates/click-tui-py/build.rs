fn main() {
    // Tells the linker to leave Python's CPython API symbols
    // unresolved until the host interpreter loads us at import time.
    pyo3_build_config::add_extension_module_link_args();
}
