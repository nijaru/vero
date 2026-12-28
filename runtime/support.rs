//! The sole staticlib link. The producer partitions its object members by crate.
extern crate vero_core;
extern crate vero_gpu;
extern crate vero_hosted;
extern crate vero_net;
extern crate vero_tasks;
extern crate vero_test;

#[global_allocator]
static ALLOCATOR: vero_core::Posix = vero_core::Posix;
