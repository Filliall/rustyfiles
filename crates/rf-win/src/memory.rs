//! Memory trimming helper on Linux.

pub fn trim_working_set() {
    #[cfg(target_env = "gnu")]
    unsafe {
        unsafe extern "C" {
            fn malloc_trim(pad: libc::size_t) -> libc::c_int;
        }
        let _ = malloc_trim(0);
    }
}
