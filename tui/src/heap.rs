//! glibc gives each busy thread a heap of its own and keeps what is freed in it: the threads that download
//! and decode pictures held most of a long run's memory in freed buffers. two heaps, and every big buffer
//! mapped on its own (handed back whole when freed), do the same work in about a third less memory at the
//! same cpu. musl and the other systems keep their own ways, and so does a `GLIBC_TUNABLES` that sets malloc.

/// call first, before any thread starts.
pub fn tame() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        if std::env::var("GLIBC_TUNABLES").is_ok_and(|t| t.contains("malloc")) {
            return;
        }
        // SAFETY: mallopt only sets allocator knobs; nothing is allocated across it, and no thread runs yet
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
            libc::mallopt(libc::M_ARENA_MAX, 2);
        }
    }
}
