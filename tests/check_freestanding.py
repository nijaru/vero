# /// script
# requires-python = ">=3.12"
# dependencies = ["unicorn==2.1.4", "pyelftools==0.32"]
# ///
"""Boot the linked AArch64 telemetry fixture (optional, no board required).

    uv run --python 3.12 tests/check_freestanding.py --vero target/debug/vero

Uses Clang's bare target and rust-lld from the active Rust toolchain.
"""

import argparse
import shutil
import subprocess
import tempfile
from pathlib import Path

from elftools.elf.constants import P_FLAGS, SH_FLAGS
from elftools.elf.elffile import ELFFile
from unicorn import (
    UC_ARCH_ARM64,
    UC_MODE_ARM,
    UC_PROT_EXEC,
    UC_PROT_READ,
    UC_PROT_WRITE,
    Uc,
)
from unicorn.arm64_const import (
    UC_ARM64_REG_PC,
    UC_ARM64_REG_W0,
    UC_ARM64_REG_W1,
    UC_ARM64_REG_W2,
    UC_ARM64_REG_X0,
)

FIXTURE = Path(__file__).resolve().with_name("freestanding")
TARGET = "aarch64-none-elf"
SECTIONS = {".text", ".rodata", ".data", ".bss", ".eh_frame", ".got"}


def check_imports(elf, expected):
    imports = {
        symbol.name
        for symbol in elf.get_section_by_name(".symtab").iter_symbols()
        if symbol.name and symbol["st_shndx"] == "SHN_UNDEF"
    }
    if imports != expected:
        raise ValueError(f"expected imports {expected}, found {imports}")


def check_image(elf):
    if (
        elf["e_type"] != "ET_EXEC"
        or elf["e_machine"] != "EM_AARCH64"
        or elf.elfclass != 64
        or not elf.little_endian
    ):
        raise ValueError("expected a little-endian AArch64 executable")
    check_imports(elf, set())
    for segment in elf.iter_segments():
        if segment["p_type"] in {"PT_INTERP", "PT_DYNAMIC", "PT_TLS"}:
            raise ValueError(f"unexpected segment {segment['p_type']}")
    # This platform runs no constructors, destructors or dynamic relocations.
    for section in elf.iter_sections():
        if section["sh_flags"] & SH_FLAGS.SHF_ALLOC and section.name not in SECTIONS:
            raise ValueError(f"unexpected section {section.name}")
    symbols = elf.get_section_by_name(".symtab")
    if elf["e_entry"] != symbols.get_symbol_by_name("_start")[0]["st_value"]:
        raise ValueError("not entering platform startup")


def boot(elf):
    cpu = Uc(UC_ARCH_ARM64, UC_MODE_ARM)
    permissions = {
        P_FLAGS.PF_R: UC_PROT_READ,
        P_FLAGS.PF_W: UC_PROT_WRITE,
        P_FLAGS.PF_X: UC_PROT_EXEC,
    }
    for segment in elf.iter_segments(type="PT_LOAD"):
        addr = segment["p_vaddr"]
        base = addr & ~4095
        end = (addr + segment["p_memsz"] + 4095) & ~4095
        prot = sum(
            mode for flag, mode in permissions.items() if segment["p_flags"] & flag
        )
        cpu.mem_map(base, end - base, prot)
        cpu.mem_write(addr, segment.data())
    halt = elf.get_section_by_name(".symtab").get_symbol_by_name("halt")[0]["st_value"]

    def call(state, sample, probe=False):
        cpu.reg_write(UC_ARM64_REG_W0, state)
        cpu.reg_write(UC_ARM64_REG_W1, sample)
        cpu.reg_write(UC_ARM64_REG_W2, int(probe))
        cpu.emu_start(elf["e_entry"], halt, count=10000)
        if cpu.reg_read(UC_ARM64_REG_PC) != halt:
            raise RuntimeError("platform did not halt within the instruction budget")
        if cpu.reg_read(UC_ARM64_REG_W1) == 1:
            return None  # Only the platform's __vero_fault sets this marker.
        return cpu.reg_read(UC_ARM64_REG_X0)

    return call


def exercise(call):
    def step(state, sample, status, after):
        actual = call(state, sample)
        expected = (status << 32) | after
        if actual != expected:
            raise AssertionError(
                f"telemetry({state:#x}, {sample:#x}): expected {expected:#x}, got {actual}"
            )
        return actual & 0xFFFFFFFF

    offer, ack, held = 65535, 65534, 1 << 31
    state = step(0, offer, 3, 0)
    for count in range(1, 9):
        state = step(state, 4095, 0, (count << 16) | (4095 * count))
    full = state
    state = step(state, 0, 7, full)
    state = step(state, 4096, 6, full)
    state = step(state, offer, 1, held | full)
    state = step(state, offer, 1, held | full)  # retry the same batch
    state = step(state, 7, 5, held | full)
    state = step(state, 4096, 5, held | full)
    state = step(state, ack, 2, 0)
    state = step(state, ack, 4, 0)  # duplicate
    state = step(state, 7, 0, 0x10007)
    state = step(state, ack, 4, 0x10007)
    state = step(state, offer, 1, held | 0x10007)
    step(state, ack, 2, 0)

    state = step(0, 0, 0, 0x10000)
    state = step(state, 4095, 0, 0x20FFF)
    step(state, 1, 0, 0x31000)
    step(0, 0xFFFFFFFF, 6, 0)
    for invalid in (9 << 16, 0x11000, held, 0xFFFFFFFF):
        for sample in (0, offer, ack):
            step(invalid, sample, 8, invalid)
    if call(0xFFFFFFFE, 0, probe=True) != 0xFFFFFFFF:
        raise AssertionError("increment failed before overflow")
    if call(0xFFFFFFFF, 0, probe=True) is not None:
        raise AssertionError("overflow did not reach __vero_fault")


def qualify(args, root):
    shutil.copytree(
        FIXTURE, root / "fixture", ignore=shutil.ignore_patterns(".vero-cache", "build")
    )
    cc = [args.clang, "-target", TARGET, "-ffreestanding", "-O2", "-c"]
    ld = [args.lld, "-flavor", "gnu"]
    build = [args.vero, "build", "fixture/src", "--freestanding", TARGET]
    exports = ["--export", "telemetry", "--export", "increment"]

    def run(*command):
        subprocess.run(command, cwd=root, check=True)

    def link(archive, *flags):
        run(*cc, *flags, "fixture/platform.c", "-o", "platform.o")
        static = [*ld, "-static", "--no-undefined", "-e", "_start"]
        run(*static, "platform.o", archive, "-o", "image.elf")

    for opt in ("0", "2"):
        archive = f"lib{opt}.a"
        run(*build, *exports, "--opt", opt, "-o", archive)
        # Resolve cross-member references without supplying any platform services.
        run(*ld, "-r", "--whole-archive", archive, "-o", "library.o")
        with ELFFile.load_from_path(root / "library.o") as library:
            check_imports(library, {"__vero_fault"})
        link(archive)
        with ELFFile.load_from_path(root / "image.elf") as image:
            check_image(image)
            exercise(boot(image))
        print(f"{TARGET} -O{opt}: telemetry and fault passed")

    link("lib2.a", "-DEXTRA_STARTUP")
    with ELFFile.load_from_path(root / "image.elf") as image:
        try:
            check_image(image)
        except ValueError as error:
            if str(error) != "unexpected section .init_array":
                raise
        else:
            raise AssertionError("accepted unapproved platform constructor")
    print("rejected unapproved startup")


def main():
    clang = Path("/opt/homebrew/opt/llvm@23/bin/clang")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vero", type=Path, default=Path("target/debug/vero"))
    parser.add_argument("--clang", type=Path, default=clang if clang.exists() else None)
    parser.add_argument("--lld", type=Path, help="path to rust-lld")
    args = parser.parse_args()
    args.vero = args.vero.resolve()
    args.clang = args.clang.resolve() if args.clang else "clang"
    if args.lld:
        args.lld = args.lld.resolve()
    else:
        lib = subprocess.check_output(["rustc", "--print", "target-libdir"], text=True)
        args.lld = Path(lib.strip()).parent / "bin/rust-lld"
    with tempfile.TemporaryDirectory() as tmp:
        qualify(args, Path(tmp))


if __name__ == "__main__":
    main()
