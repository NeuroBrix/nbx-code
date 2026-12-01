//! The network rule on Linux as a seccomp-BPF program (design page §20): `socket()` of any family but `AF_UNIX` is
//! refused with EPERM, and so is `io_uring_setup` (a way to open sockets around a socket filter); an x32 call is
//! refused; another architecture than the one built for kills the process. Built as data here, loaded by
//! `landlock.rs` in the child; tested by running the program in a small interpreter (the tests below).

/// One BPF instruction (`struct sock_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct Filter {
    pub(crate) code: u16,
    pub(crate) jt: u8,
    pub(crate) jf: u8,
    pub(crate) k: u32,
}

/// The kernel's numbers (include/uapi/linux/{bpf_common,filter,seccomp,audit}.h; arch/*/unistd tables).
const LD_W_ABS: u16 = 0x20;
const JEQ_K: u16 = 0x15;
const JGE_K: u16 = 0x35;
const RET_K: u16 = 0x06;
pub(crate) const RET_ALLOW: u32 = 0x7fff_0000;
pub(crate) const RET_KILL_PROCESS: u32 = 0x8000_0000;
pub(crate) const RET_EPERM: u32 = 0x0005_0000 | 1;
const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;
const OFFSET_ARG0_LOW: u32 = 16;
const X32_BIT: u32 = 0x4000_0000;
const AF_UNIX: u32 = 1;
const IO_URING_SETUP: u32 = 425;

/// The architecture's audit number and its `socket` syscall number.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Arch {
    pub(crate) audit: u32,
    pub(crate) socket: u32,
}

pub(crate) const X86_64: Arch = Arch { audit: 0xC000_003E, socket: 41 };
pub(crate) const AARCH64: Arch = Arch { audit: 0xC000_00B7, socket: 198 };

/// The architecture this build runs on, if the filter knows it.
pub(crate) fn this_arch() -> Option<Arch> {
    match std::env::consts::ARCH {
        "x86_64" => Some(X86_64),
        "aarch64" => Some(AARCH64),
        _ => None,
    }
}

const fn op(code: u16, k: u32, jt: u8, jf: u8) -> Filter {
    Filter { code, jt, jf, k }
}

/// The program. Jumps are counted from the next instruction (the comments name where they land).
pub(crate) fn program(arch: Arch) -> Vec<Filter> {
    vec![
        op(LD_W_ABS, OFFSET_ARCH, 0, 0),            // 0
        op(JEQ_K, arch.audit, 1, 0),                // 1: the right arch -> 3, else -> 2
        op(RET_K, RET_KILL_PROCESS, 0, 0),          // 2
        op(LD_W_ABS, OFFSET_NR, 0, 0),              // 3
        op(JGE_K, X32_BIT, 5, 0),                   // 4: an x32 call -> 10 (EPERM)
        op(JEQ_K, IO_URING_SETUP, 4, 0),            // 5: io_uring_setup -> 10 (EPERM)
        op(JEQ_K, arch.socket, 0, 2),               // 6: socket -> 7, anything else -> 9 (allow)
        op(LD_W_ABS, OFFSET_ARG0_LOW, 0, 0),        // 7: its family
        op(JEQ_K, AF_UNIX, 0, 1),                   // 8: AF_UNIX -> 9 (allow), else -> 10 (EPERM)
        op(RET_K, RET_ALLOW, 0, 0),                 // 9
        op(RET_K, RET_EPERM, 0, 0),                 // 10
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The classic-BPF subset the program uses, run over one call (arch, number, first argument).
    fn run(program: &[Filter], arch: u32, nr: u32, arg0: u32) -> u32 {
        let (mut pc, mut acc) = (0usize, 0u32);
        loop {
            let f = program[pc];
            pc += 1;
            match f.code {
                LD_W_ABS => acc = match f.k { OFFSET_NR => nr, OFFSET_ARCH => arch, OFFSET_ARG0_LOW => arg0, k => panic!("load at {k}") },
                JEQ_K => pc += usize::from(if acc == f.k { f.jt } else { f.jf }),
                JGE_K => pc += usize::from(if acc >= f.k { f.jt } else { f.jf }),
                RET_K => return f.k,
                c => panic!("opcode {c:#x}"),
            }
        }
    }

    #[test]
    fn only_unix_sockets_are_opened_and_io_uring_and_x32_are_refused() {
        for arch in [X86_64, AARCH64] {
            let p = program(arch);
            assert_eq!(run(&p, arch.audit, arch.socket, AF_UNIX), RET_ALLOW, "AF_UNIX stays: local tools talk over it");
            assert_eq!(run(&p, arch.audit, arch.socket, 2), RET_EPERM, "AF_INET refused");
            assert_eq!(run(&p, arch.audit, arch.socket, 10), RET_EPERM, "AF_INET6 refused");
            assert_eq!(run(&p, arch.audit, arch.socket, 16), RET_EPERM, "AF_NETLINK refused");
            assert_eq!(run(&p, arch.audit, IO_URING_SETUP, 0), RET_EPERM);
            assert_eq!(run(&p, arch.audit, X32_BIT | 41, 2), RET_EPERM, "an x32 call refused");
            assert_eq!(run(&p, arch.audit, 0, 0), RET_ALLOW, "any other call runs");
            assert_eq!(run(&p, 0x4000_0003, arch.socket, 2), RET_KILL_PROCESS, "another architecture: killed");
        }
    }

    #[test]
    fn the_two_architectures_differ_only_in_their_numbers() {
        let (x, a) = (program(X86_64), program(AARCH64));
        assert_eq!(x.len(), a.len());
        let differ: Vec<usize> = (0..x.len()).filter(|i| x[*i] != a[*i]).collect();
        assert_eq!(differ, [1, 6], "the arch check and the socket number");
    }
}
