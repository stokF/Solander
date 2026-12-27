//! Checks that the Windows .exe has the protections it should. They're set by
//! linker options that are easy to lose without noticing, so this reads them
//! back from the finished file.
//!
//! Layout: <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>.

#![cfg(windows)]

struct Exe(Vec<u8>);

impl Exe {
    fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.0[at..at + 2].try_into().unwrap())
    }

    fn u32(&self, at: usize) -> usize {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap()) as usize
    }

    /// Where the "optional" header starts, past the signature and file header.
    fn optional_header(&self) -> usize {
        let start = self.u32(0x3C);
        assert_eq!(&self.0[start..start + 4], b"PE\0\0");
        assert_eq!(self.u16(start + 24), 0x20B, "a 64-bit program");
        start + 24
    }

    /// Where in the file something is, given its address once loaded.
    fn position(&self, address: usize) -> usize {
        let header = self.optional_header();
        let sections = header + usize::from(self.u16(header - 4));
        let count = usize::from(self.u16(header - 18));
        (0..count)
            .map(|n| sections + n * 40)
            .find_map(|section| {
                let (start, size) = (self.u32(section + 12), self.u32(section + 16));
                (start..start + size)
                    .contains(&address)
                    .then(|| address - start + self.u32(section + 20))
            })
            .expect("an address inside the file")
    }

    /// One of the tables the optional header points to.
    fn directory(&self, index: usize) -> usize {
        let address = self.u32(self.optional_header() + 112 + index * 8);
        assert_ne!(address, 0, "no table {index}");
        self.position(address)
    }

    /// The DLLs Windows loads before the program starts, in lower case.
    fn dlls(&self) -> Vec<String> {
        let table = self.directory(1);
        (0..)
            .map(|n| self.u32(table + n * 20 + 12))
            .take_while(|&name| name != 0)
            .map(|name| {
                let name = self.0[self.position(name)..].split(|&byte| byte == 0);
                String::from_utf8_lossy(name.into_iter().next().unwrap()).to_lowercase()
            })
            .collect()
    }
}

#[test]
fn the_exe_has_its_protections() {
    let exe = Exe(std::fs::read(env!("CARGO_BIN_EXE_solander")).unwrap());
    let flags = exe.u16(exe.optional_header() + 70);
    let mut wanted = vec![
        (0x0020, "random addresses can use the whole 64-bit range"),
        (0x0040, "loads at a random address"),
        (0x0100, "data can't be run as code"),
    ];
    if cfg!(target_env = "msvc") {
        wanted.push((0x4000, "Control Flow Guard"));
    }
    for (flag, meaning) in wanted {
        assert!(flags & flag != 0, "missing: {meaning} ({flags:#06x})");
    }

    let dlls = exe.dlls();
    assert!(dlls.contains(&"kernel32.dll".to_owned()), "{dlls:?}");
    // These two need Microsoft's linker, which the releases are built with.
    if cfg!(target_env = "msvc") {
        assert_eq!(
            exe.u16(exe.directory(10) + 78),
            0x800,
            "DLLs should load from the Windows folder only"
        );
        assert!(
            !dlls.iter().any(|dll| dll.starts_with("vcruntime")),
            "the C runtime should be built in: {dlls:?}"
        );
    }
}
