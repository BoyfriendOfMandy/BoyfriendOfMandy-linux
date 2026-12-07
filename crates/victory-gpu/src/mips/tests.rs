//! Tests of the mip handles (build plan part A3). The handles, the buffers and the queue of uploads are the process's:
//! each test that touches them holds [`serial`].

use super::*;

/// The module's state is the process's: one test at a time touches it.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    drop(take());
    guard
}

/// A title texture description: 2D, `w` x `h`, `layers` slices and `levels` levels, R8G8B8A8 (28), in swizzle mode
/// `mode` (64 KiB S: 9; 4 KiB S: 5).
fn words(w: u32, h: u32, layers: u16, levels: u16, mode: u32) -> [u32; 14] {
    [3, 0, 0, 0, w, 0, h, u32::from(layers) | u32::from(levels) << 16, 28, 1, 0, 0x100 | mode, 0, 0]
}

fn range(kind: Kind, desc: [u32; 14], first: u32, size: u64) -> Range {
    Range { kind, texinfo: 0x1000, class: 7, desc, first, size, cpu_read: false, shifted: false, content: None }
}

/// The texture's levels as linear images, each slice's levels after the slice before (bytes from a counter, so no two
/// texels of a slice look alike), and its tiled image in the console's layout.
fn texture(layout: &Layout) -> (Vec<Vec<Vec<u8>>>, Vec<u8>) {
    let mut tiled = vec![0u8; layout.size as usize];
    let mut n = 0u32;
    let images = (0..layout.slices)
        .map(|slice| {
            (0..layout.desc.mips)
                .map(|level| {
                    let m = &layout.mips[level as usize];
                    let row = (m.width * layout.desc.element_bytes) as usize;
                    let image: Vec<u8> = (0..row * m.height as usize)
                        .map(|_| {
                            n = n.wrapping_add(1);
                            (n.wrapping_mul(2_654_435_761) >> 13) as u8
                        })
                        .collect();
                    layout.tile(&mut tiled, level, slice, &image, row, row * m.height as usize).expect("tiled");
                    image
                })
                .collect()
        })
        .collect();
    (images, tiled)
}

/// A storage request of `bytes` into `[at, at + bytes.len())`: enqueued (its hold taken), written, and ended.
fn request(at: *mut u8, bytes: &[u8]) {
    enqueued(at as usize, bytes.len());
    // SAFETY: a destination `read_into` gave, held by the request.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len()) };
    finished(at as usize, bytes.len(), true);
}

/// The pieces the drain would upload, by (level, slice).
fn queued() -> BTreeMap<(u32, u32), Piece> {
    let mut out = BTreeMap::new();
    for Op::Upload { pieces, .. } in take() {
        for p in pieces {
            out.insert((p.level, p.slice), p);
        }
    }
    out
}

#[test]
fn a_handle_has_its_shape_and_is_no_address() {
    let h = handle_of(5, 3);
    assert!(is_handle(h));
    assert_eq!(parts(h), Some((5, 3)));
    assert!(!is_handle(0x7FF6_0000_1000), "a title address is no handle");
    assert_eq!(parts(h | 1 << 50), None, "a value with other bits set has no handle's shape");
    assert!(h < 1 << 63 && h & HANDLE != 0);
}

#[test]
fn a_handle_used_after_its_release_names_no_record_and_generation_0_never() {
    let _s = serial();
    let desc = words(64, 64, 1, 7, 9);
    let a = hand_out(&range(Kind::InPlace, desc, 0, 1 << 20));
    assert!(crate::texevents::handle_hosted(a).is_some(), "registered at its hand-out");
    assert!(!reads_pending(a));
    release(a);
    assert!(crate::texevents::handle_hosted(a).is_none(), "and gone at its release");
    assert!(with_mips(|m| record(m, a).err()) == Some(STALE));
    let b = hand_out(&range(Kind::InPlace, desc, 0, 1 << 20));
    assert_ne!(a, b, "a new generation");
    let (index, generation) = parts(b).unwrap();
    assert!(with_mips(|m| record(m, handle_of(index, 0)).err()) == Some(UNKNOWN));
    assert_ne!(generation, 0);
    release(b);
}

#[test]
fn pieces_landed_join_and_a_byte_twice_is_said() {
    let mut landed = BTreeMap::new();
    assert_eq!(cover(&mut landed, 10, 20), (10, false));
    assert_eq!(cover(&mut landed, 30, 40), (10, false));
    assert_eq!(cover(&mut landed, 20, 30), (10, false), "touching both: joined");
    assert_eq!(landed.len(), 1);
    assert_eq!(cover(&mut landed, 15, 45), (5, true), "overlapping: only the new bytes count");
    assert_eq!(landed.into_iter().collect::<Vec<_>>(), [(10, 45)]);
}

/// A whole level set read whole, in two requests that land in reverse order: once every byte has landed, each level
/// detiled is the level as it was tiled; the change completes then and not before, and the handle shows it.
#[test]
fn a_whole_set_read_in_pieces_detiles_every_level_as_it_was() {
    let _s = serial();
    let desc = words(256, 256, 1, 9, 9);
    let layout = layout_of(&key_of(&desc)).expect("a layout");
    let (images, tiled) = texture(&layout);
    let h = hand_out(&range(Kind::Whole, desc, 0, layout.size));
    let at = read_into(h, 0, layout.size);
    issued(h);
    assert!(reads_pending(h), "until its bytes land");
    let half = tiled.len() / 2;
    // SAFETY: inside the buffer of `layout.size` bytes.
    request(unsafe { at.add(half) }, &tiled[half..]);
    assert!(take().is_empty() && reads_pending(h), "half landed: nothing yet");
    request(at, &tiled[..half]);
    assert!(!reads_pending(h));
    let pieces = queued();
    assert_eq!(pieces.len(), 9);
    for (level, image) in images[0].iter().enumerate() {
        let p = &pieces[&(level as u32, 0)];
        assert_eq!(&p.bytes, image, "level {level}");
        assert_eq!(p.sub, level as u32);
    }
    assert_eq!(crate::texevents::handle_hosted(h).and_then(|e| e.shown()), Some(0));
    release(h);
}

/// A whole range of the levels from 3 on is the start of the full image (the smaller levels lie nearest it): read at
/// offset 0, its levels come back as they were, and only those.
#[test]
fn a_whole_range_of_the_smaller_levels_is_the_images_start() {
    let _s = serial();
    let desc = words(256, 256, 1, 9, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let (images, tiled) = texture(&layout);
    let bytes = layout.bytes_from(3);
    assert!(bytes < layout.size);
    let h = hand_out(&range(Kind::Whole, desc, 3, bytes));
    let at = read_into(h, 0, bytes);
    issued(h);
    request(at, &tiled[..bytes as usize]);
    let pieces = queued();
    assert_eq!(pieces.keys().map(|k| k.0).collect::<Vec<_>>(), (3..9).collect::<Vec<_>>());
    for level in 3..9 {
        assert_eq!(pieces[&(level, 0)].bytes, images[0][level as usize], "level {level}");
    }
    release(h);
}

/// An in-place handle of an array of two slices: its first change reads levels 4 on per slice at their places, its
/// growth to level 2 reads levels 2 and 3; each piece comes back as it was, with the subresource of its slice; the
/// growth completes only once its reads have landed, and a drop reads nothing.
#[test]
fn an_in_place_handle_grows_and_shrinks_level_by_level() {
    let _s = serial();
    let desc = words(128, 128, 2, 8, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let (images, tiled) = texture(&layout);
    let h = hand_out(&range(Kind::InPlace, desc, 4, layout.size));
    let read_levels = |levels: std::ops::Range<u32>| {
        for slice in 0..layout.slices {
            for level in levels.clone() {
                let (a, b) = place(&layout, level, slice);
                let at = read_into(h, a, b - a);
                request(at, &tiled[a as usize..b as usize]);
            }
        }
    };
    read_levels(4..8);
    issued(h);
    let pieces = queued();
    assert_eq!(pieces.len(), 4 * 2);
    for slice in 0..2u32 {
        for level in 4..8u32 {
            let p = &pieces[&(level, slice)];
            assert_eq!(p.bytes, images[slice as usize][level as usize], "level {level} slice {slice}");
            assert_eq!(p.sub, slice * 8 + level);
        }
    }
    set_levels(h, 2);
    assert_eq!(crate::texevents::handle_hosted(h).and_then(|e| e.shown()), Some(4), "the growth is not shown yet");
    read_levels(2..4);
    issued(h);
    assert_eq!(crate::texevents::handle_hosted(h).and_then(|e| e.shown()), Some(2));
    let pieces = queued();
    assert_eq!(pieces.keys().copied().collect::<Vec<_>>(), [(2, 0), (2, 1), (3, 0), (3, 1)]);
    assert_eq!(pieces[&(3, 1)].bytes, images[1][3]);
    set_levels(h, 5);
    issued(h);
    assert!(take().is_empty(), "a drop reads and uploads nothing");
    assert_eq!(crate::texevents::handle_hosted(h).and_then(|e| e.shown()), Some(5));
    release(h);
}

/// Changes complete in the order they were opened: a growth whose reads land before those of the change before it
/// waits for it.
#[test]
fn changes_complete_in_their_order() {
    let _s = serial();
    let desc = words(128, 128, 1, 8, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let (_, tiled) = texture(&layout);
    let h = hand_out(&range(Kind::InPlace, desc, 6, layout.size));
    let slice = |level: u32| {
        let (a, b) = place(&layout, level, 0);
        (a, &tiled[a as usize..b as usize])
    };
    let (a6, bytes6) = slice(6);
    let first = read_into(h, a6, bytes6.len() as u64);
    issued(h);
    set_levels(h, 5);
    let (a5, bytes5) = slice(5);
    let second = read_into(h, a5, bytes5.len() as u64);
    issued(h);
    request(second, bytes5);
    let shown = || crate::texevents::handle_hosted(h).and_then(|e| e.shown());
    assert_eq!(shown(), None, "the growth's reads landed first: nothing shown before the first change");
    request(first, bytes6);
    assert_eq!(shown(), Some(5), "both complete, in order");
    drop(take());
    release(h);
}

/// The plan's row on reads in flight when a handle goes: a read into a handle's buffer enqueued before the handle's
/// release writes memory that is still there (its hold keeps it), lands, and is dropped: nothing is uploaded for a
/// handle that is gone. Negative control: a read of a live handle is uploaded.
#[test]
fn a_read_in_flight_when_its_handle_goes_lands_in_memory_still_there_and_is_dropped() {
    let _s = serial();
    let desc = words(64, 64, 1, 7, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let (_, tiled) = texture(&layout);
    let dropped = COUNT[DROPPED].load(Relaxed);
    for live in [false, true] {
        let h = hand_out(&range(Kind::Whole, desc, 0, layout.size));
        let at = read_into(h, 0, layout.size);
        issued(h);
        enqueued(at as usize, tiled.len());
        if !live {
            release(h);
            assert!(crate::texevents::handle_hosted(h).is_none());
        }
        // The worker writes the destination after the release: the hold keeps the memory.
        // SAFETY: the destination the request holds.
        unsafe { std::ptr::copy_nonoverlapping(tiled.as_ptr(), at, tiled.len()) };
        finished(at as usize, tiled.len(), true);
        let ops = take();
        if live {
            assert_eq!(ops.len(), 1, "a live handle's read is uploaded");
            release(h);
        } else {
            assert!(ops.is_empty(), "nothing uploaded for a handle that is gone");
            assert_eq!(COUNT[DROPPED].load(Relaxed), dropped + 1);
        }
    }
    assert_eq!(BUFFERS.load(Relaxed), 0, "every buffer landed and went");
    assert_eq!(HOLDING.load(Relaxed), 0, "and every hold with its request");
}

/// A request dropped unrun gives its hold back and lands nothing.
#[test]
fn a_request_dropped_unrun_lands_nothing() {
    let _s = serial();
    let desc = words(64, 64, 1, 7, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let h = hand_out(&range(Kind::Whole, desc, 0, layout.size));
    let at = read_into(h, 0, layout.size);
    issued(h);
    enqueued(at as usize, layout.size as usize);
    assert_eq!(HOLDING.load(Relaxed), 1);
    ended(at as usize, layout.size as usize);
    assert_eq!(HOLDING.load(Relaxed), 0);
    assert!(reads_pending(h), "its bytes never landed");
    assert!(take().is_empty());
    release(h);
    with_mips(|m| m.buffers.clear());
    BUFFERS.store(0, Relaxed);
}

/// The processor's reader's handle keeps a plain image of level 0 (every slice) once it is detiled; another handle
/// keeps none.
#[test]
fn the_processor_readers_handle_keeps_level_0_plain() {
    let _s = serial();
    let desc = words(64, 32, 1, 6, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let (images, tiled) = texture(&layout);
    for cpu_read in [true, false] {
        let mut r = range(Kind::Whole, desc, 0, layout.size);
        r.cpu_read = cpu_read;
        let h = hand_out(&r);
        assert!(cpu_image(h).is_none(), "nothing before its reads");
        let at = read_into(h, 0, layout.size);
        issued(h);
        request(at, &tiled);
        drop(take());
        match cpu_image(h) {
            Some(image) => {
                assert!(cpu_read);
                assert_eq!((image.width, image.height, image.depth, image.row_bytes, image.rows), (64, 32, 1, 256, 32));
                assert_eq!(&image.bytes[..], &images[0][0][..]);
            }
            None => assert!(!cpu_read, "the reader's handle has its image"),
        }
        release(h);
    }
}

/// A shifted whole range (a cube's whole range from level 1 on, laid out as the description shifted to level 1): its
/// pieces are the full texture's levels 1 on, at their subresources of the full texture.
#[test]
fn a_shifted_range_is_detiled_by_the_shifted_layout() {
    let _s = serial();
    let desc = words(64, 64, 6, 7, 9);
    let shifted = shifted_layout(&key_of(&desc), 1).unwrap();
    assert_eq!((shifted.desc.width, shifted.desc.mips), (32, 6));
    let (images, tiled) = texture(&shifted);
    let mut r = range(Kind::Whole, desc, 1, shifted.size);
    r.shifted = true;
    let h = hand_out(&r);
    let at = read_into(h, 0, shifted.size);
    issued(h);
    request(at, &tiled);
    let pieces = queued();
    assert_eq!(pieces.len(), 6 * 6);
    for face in 0..6u32 {
        for level in 1..7u32 {
            let p = &pieces[&(level, face)];
            assert_eq!(p.bytes, images[face as usize][level as usize - 1], "level {level} face {face}");
            assert_eq!(p.sub, face * 7 + level);
        }
    }
    release(h);
}

/// The plan's row on the stream pool's counter, through the functions the replaced mip streaming calls: a small whole
/// handle is fed in at its hand-out and out at its release, a large one is the title's own count; the counter
/// balances. Negative control: with the feed removed, the title's release of a small range takes off bytes no one
/// added, and the counter drifts below what is held.
#[test]
fn the_stream_pool_counter_balances_through_the_mip_functions_and_drifts_without_the_feed() {
    let _s = serial();
    thread_local! {
        static COUNTER: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    }
    FEED_IN_TEST.set(Some(|bytes| COUNTER.set(COUNTER.get() + bytes)));
    let held = 5 << 16;
    COUNTER.set(held);
    let desc = words(64, 64, 1, 7, 9);
    let small = 0x3000u32;
    let large = 0x2_0000u32;
    assert!(super::small(small) && !super::small(large));
    let a = hand_out_whole(&range(Kind::Whole, desc, 0, u64::from(small)), small);
    assert_eq!(COUNTER.get(), held + i64::from(small), "a small handle fed in at its hand-out");
    let b = hand_out_whole(&range(Kind::Whole, desc, 0, u64::from(large)), large);
    assert_eq!(COUNTER.get(), held + i64::from(small), "a large one is the title's count");
    assert_eq!(release_whole(b, large), Given::Title);
    assert_eq!(release_whole(a, small), Given::Fed(small));
    assert_eq!(COUNTER.get(), held, "balanced");
    assert_eq!(release_whole(0x7FF6_0000_0000, small), Given::Nothing, "no handle: nothing given");
    assert_eq!(COUNTER.get(), held);
    // The feed removed: the small range is not counted at its hand-out, and the title's release still takes it off.
    FEED_IN_TEST.set(Some(|_| {}));
    let c = hand_out_whole(&range(Kind::Whole, desc, 0, u64::from(small)), small);
    let title_release = |bytes: u32| COUNTER.set(COUNTER.get() - i64::from(bytes));
    title_release(small);
    assert_eq!(COUNTER.get(), held - i64::from(small), "it drifts below what is held");
    FEED_IN_TEST.set(None);
    let _ = c;
}

/// A live handle's memory is all there for the slots (its levels are on the card); a released one's, or a handle's
/// never handed out, is none; the key a texture is made with is the handle's whatever the view says.
#[test]
fn a_live_handle_is_there_and_a_released_one_is_not() {
    let _s = serial();
    let desc = words(64, 64, 1, 7, 9);
    let h = hand_out(&range(Kind::InPlace, desc, 0, 1 << 20));
    assert_eq!(mapped(h, 4096), 4096);
    let mut other = desc;
    other[1] = 0xDEAD;
    assert_eq!(key_at(h, &other), Some(key_of(&desc)), "the filler words are no part of the key");
    other[8] = 71;
    assert_eq!(key_at(h, &other), Some(key_of(&desc)), "another description is shown as the handle's");
    release(h);
    assert_eq!(mapped(h, 4096), 0);
    assert_eq!(key_at(h, &desc), None);
    assert_eq!(mapped(handle_of(1 << 20, 9), 64), 0);
}

/// The layer's texture at a handle (`crate::resource::texture_at`): none for a handle not known; one object for the
/// handle's life whatever the view's filler words; no title memory, and all of it there for the slots
/// (`crate::texture::mapped_bytes`). Negative control: a texture at a title address is today's, its memory there.
#[cfg(windows)]
#[test]
fn a_texture_at_a_handle_is_its_one_object_with_no_title_memory() {
    let _s = serial();
    let desc = words(64, 64, 1, 7, 9);
    assert!(crate::resource::texture_at(handle_of(3, 1), &desc).is_none(), "a handle not known: none");
    let h = hand_out(&range(Kind::InPlace, desc, 0, 1 << 20));
    let a = crate::resource::texture_at(h, &desc).expect("made at the handle");
    let mut filler = desc;
    filler[1] = 7;
    assert_eq!(crate::resource::texture_at(h, &filler), Some(a), "one object for the handle");
    assert!(crate::resource::texture_memory(a).is_none(), "no title memory at a handle");
    assert_eq!(crate::texture::mapped_bytes(h as *const u8, 4096), 4096, "all there for the slots");
    let layout = layout_of(&key_of(&desc)).unwrap();
    let memory = Box::leak(vec![0u8; layout.size as usize + 65536].into_boxed_slice());
    let at = (memory.as_ptr() as u64).next_multiple_of(65536);
    let b = crate::resource::texture_at(at, &desc).expect("today's");
    assert!(crate::resource::texture_memory(b).is_some_and(|(m, _)| m as u64 == at), "its memory where it is");
    let waiting = || LINGER.lock().unwrap().as_ref().map_or(0, |q| q.len());
    let before = waiting();
    release(h);
    assert_eq!(crate::texture::mapped_bytes(h as *const u8, 4096), 0, "a released handle's: none");
    assert_eq!(waiting(), before + 1, "its object waits to be let go");
}

#[test]
fn the_line_says_the_counts_and_only_the_premises_broken() {
    let mut c = [0u64; COUNTS];
    c[HANDED_WHOLE] = 3;
    c[HANDED_IN_PLACE] = 2;
    c[UPLOADS] = 7;
    c[UPLOAD_BYTES] = 2_000_000;
    let mut wrong = [0u64; PREMISES];
    let text = line(&c, &wrong);
    assert!(text.contains("handles 3 whole, 2 in place"), "{text}");
    assert!(text.contains("uploaded 7 pieces (2.0 MB)"), "{text}");
    assert!(text.ends_with("premises: none"), "{text}");
    wrong[STALE] = 4;
    let text = line(&c, &wrong);
    assert!(text.ends_with("premises: a handle used after its release 4"), "{text}");
}

/// WARP: a level set handed out, read and landed through the path, uploaded into a texture by the drain's recording,
/// reads back equal, every level.
#[cfg(windows)]
#[test]
fn warp_levels_uploaded_through_the_path_read_back_equal() {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
    use windows::core::Interface;
    let _s = serial();
    let Some(device) = crate::inplace::tests::warp() else {
        eprintln!("no software device: skipped");
        return;
    };
    let desc = words(128, 64, 1, 8, 9);
    let layout = layout_of(&key_of(&desc)).unwrap();
    let (images, tiled) = texture(&layout);
    let h = hand_out(&range(Kind::Whole, desc, 0, layout.size));
    let at = read_into(h, 0, layout.size);
    issued(h);
    request(at, &tiled);
    let ops = take();
    let Op::Upload { pieces, .. } = &ops[0];
    // SAFETY (the rest): D3D12 calls on objects of this test, each waited for before its objects go.
    unsafe {
        let mut texture: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: 128,
                    Height: 64,
                    DepthOrArraySize: 1,
                    MipLevels: 8,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut texture,
            )
            .unwrap();
        let texture = texture.unwrap();
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        let items = [(texture.clone(), 0u32, pieces.iter().collect::<Vec<_>>())];
        let upload = record_uploads(&device, &list, &items).expect("recorded");
        // Every level back into a readback buffer, at its footprint.
        let d = texture.GetDesc();
        let mut footprints = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); 8];
        let mut rows = [0u32; 8];
        let mut total = 0u64;
        device.GetCopyableFootprints(&d, 0, 8, 0, Some(footprints.as_mut_ptr()), Some(rows.as_mut_ptr()), None, Some(&mut total));
        let mut back: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: total,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut back,
            )
            .unwrap();
        let back = back.unwrap();
        list.ResourceBarrier(&[crate::host::transition(&texture, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        for (sub, f) in footprints.iter().enumerate() {
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&back),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *f },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: sub as u32 },
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        }
        list.Close().unwrap();
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Signal(&fence, 1).unwrap();
        let event = CreateEventW(None, false, false, None).unwrap();
        fence.SetEventOnCompletion(1, event).unwrap();
        WaitForSingleObject(event, INFINITE);
        let mut data = std::ptr::null_mut();
        back.Map(0, None, Some(&mut data)).unwrap();
        let data = data.cast::<u8>();
        for (level, image) in images[0].iter().enumerate() {
            let f = footprints[level];
            let row = image.len() / rows[level] as usize;
            for y in 0..rows[level] as usize {
                let got = std::slice::from_raw_parts(data.add(f.Offset as usize + y * f.Footprint.RowPitch as usize), row);
                assert_eq!(got, &image[y * row..(y + 1) * row], "level {level} row {y}");
            }
        }
        back.Unmap(0, None);
        drop((upload, allocator));
    }
    release(h);
}
