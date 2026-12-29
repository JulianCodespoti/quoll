//! Large blocks of memory get pages of their own and give them back at once. On the common heap, pictures that live for a
//! moment left holes between small things that stay: 9 MB were held for 3 in use after an hour.

use std::alloc::{GlobalAlloc, Layout, System};
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

pub struct Pages;

/// From this size on. Below it the common heap is quicker, and its own small blocks fit into each other's places.
const LARGE: usize = 32 << 10;
const PAGE: usize = 4096;

fn large(l: &Layout) -> bool {
    l.size() >= LARGE && l.align() <= PAGE
}

unsafe impl GlobalAlloc for Pages {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if large(&l) {
            unsafe { VirtualAlloc(None, l.size(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) }.cast()
        } else {
            unsafe { System.alloc(l) }
        }
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        // New pages are empty.
        if large(&l) { unsafe { self.alloc(l) } } else { unsafe { System.alloc_zeroed(l) } }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if large(&l) {
            let _ = unsafe { VirtualFree(p.cast(), 0, MEM_RELEASE) };
        } else {
            unsafe { System.dealloc(p, l) }
        }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let new = unsafe { Layout::from_size_align_unchecked(size, l.align()) };
        match (large(&l), large(&new)) {
            (false, false) => unsafe { System.realloc(p, l, size) },
            (true, true) if l.size().div_ceil(PAGE) == size.div_ceil(PAGE) => p,
            _ => unsafe {
                let to = self.alloc(new);
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(p, to, l.size().min(size));
                    self.dealloc(p, l);
                }
                to
            },
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocks_keep_what_is_in_them_as_they_grow_and_shrink() {
        let mut v: Vec<u32> = Vec::new();
        for i in 0..200_000 {
            v.push(i);
        }
        assert!(v.iter().enumerate().all(|(i, x)| *x == i as u32));
        for n in [100_000, 8_300, 8_100, 50] {
            v.truncate(n);
            v.shrink_to_fit();
            assert!(v.len() == n && v.iter().enumerate().all(|(i, x)| *x == i as u32));
        }
        assert!(vec![0u8; 1 << 20].iter().all(|b| *b == 0));
    }
}
