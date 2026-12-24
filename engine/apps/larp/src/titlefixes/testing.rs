//! Memory that can run, for the tests of this folder, and the title's image as it is mapped.

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(at: *const u8, bytes: usize, kind: u32, protect: u32) -> *mut u8;
}
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;

pub enum Access {
    ReadWrite,
    ReadExecute,
}

/// Memory kept for the test process's life: stand-ins and stubs lie near it.
pub struct Mapping {
    at: usize,
    len: usize,
}

impl Mapping {
    pub fn anonymous(len: usize, _: Access) -> Option<Self> {
        // SAFETY: a new allocation.
        let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        (at != 0).then_some(Self { at, len })
    }

    pub fn as_mut_slice(&mut self) -> Option<&mut [u8]> {
        // SAFETY: this mapping's own memory.
        Some(unsafe { std::slice::from_raw_parts_mut(self.at as *mut u8, self.len) })
    }

    /// Everything may run from the start.
    pub fn protect(&mut self, _: std::ops::Range<usize>, _: Access) -> Option<()> {
        Some(())
    }

    pub fn addr(&self) -> usize {
        self.at
    }
}

pub fn code(bytes: &[u8]) -> Option<std::ptr::NonNull<u8>> {
    let mut map = Mapping::anonymous(bytes.len(), Access::ReadWrite)?;
    map.as_mut_slice()?.copy_from_slice(bytes);
    std::ptr::NonNull::new(map.addr() as *mut u8)
}

/// The executable `LARP_TEST_TITLE` names, laid out as the loader maps it (no relocations: the fixes
/// compare code, which has none).
pub fn title() -> Mapping {
    let path = std::env::var_os("LARP_TEST_TITLE").expect("LARP_TEST_TITLE names the title's executable");
    let file = std::fs::read(path).expect("the title's executable");
    let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let half = |at: usize| u16::from_le_bytes(file[at..at + 2].try_into().unwrap()) as usize;
    let pe = word(0x3C);
    let optional = pe + 24;
    let mut map = Mapping::anonymous(word(optional + 56), Access::ReadWrite).unwrap();
    let image = map.as_mut_slice().unwrap();
    let headers = word(optional + 60);
    image[..headers].copy_from_slice(&file[..headers]);
    for i in 0..half(pe + 6) {
        let section = optional + half(pe + 20) + 40 * i;
        let (virtual_size, at, raw_size, raw) = (word(section + 8), word(section + 12), word(section + 16), word(section + 20));
        let len = raw_size.min(virtual_size);
        image[at..at + len].copy_from_slice(&file[raw..raw + len]);
    }
    map
}

/// [`title`] with its relocations for where it lies: its code runs, as far as it calls no import.
pub fn title_running() -> usize {
    let mut map = title();
    let base = map.addr();
    let image = map.as_mut_slice().unwrap();
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let long = |b: &[u8], at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
    let optional = word(image, 0x3C) + 24;
    let by = (base as u64).wrapping_sub(long(image, optional + 24));
    let (mut at, len) = (word(image, optional + 152), word(image, optional + 156));
    let end = at + len;
    while at + 8 <= end {
        let (page, block) = (word(image, at), word(image, at + 4));
        for e in (at + 8..at + block).step_by(2) {
            let entry = u16::from_le_bytes([image[e], image[e + 1]]) as usize;
            if entry >> 12 == 10 {
                let slot = page + (entry & 0xFFF);
                let value = long(image, slot).wrapping_add(by);
                image[slot..slot + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        at += block.max(8);
    }
    base
}
