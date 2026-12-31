use super::{Outcome, Payload, RenderedCard};
use anyhow::{Context, Result, ensure};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingFormation, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSPasteboardItem,
    NSPasteboardWriting, NSWindow,
};
use objc2_foundation::{NSArray, NSData, NSPoint, NSRect, NSSize, NSString, NSURL};
use std::{cell::Cell, ffi::c_void};

unsafe extern "C" {
    fn ggg_ding_begin(source: *const c_void) -> *mut c_void;
    fn ggg_ding_end(receiver: *mut c_void, number: &mut i32, x: &mut f64, y: &mut f64) -> i32;
    fn ggg_ding_editor(pid: i32, number: i32, x: f64, y: f64, focus: bool) -> bool;
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Destination {
    pub pid: i32,
    number: i32,
    x: f64,
    y: f64,
}

impl Destination {
    pub(crate) fn is_editor(&self, focus: bool) -> bool {
        // SAFETY: The Swift worker API takes values only and rechecks window
        // identity, bounds and the current keyboard recipient on every call.
        unsafe { ggg_ding_editor(self.pid, self.number, self.x, self.y, focus) }
    }
}

type Callback = Box<dyn FnOnce(Outcome)>;
struct Completion {
    done: Cell<Option<Callback>>,
    receiver: Cell<*mut c_void>,
}

impl Completion {
    fn finish(&self) -> Option<Destination> {
        let receiver = self.receiver.take();
        if receiver.is_null() {
            return None;
        }
        let mut dest = Destination::default();
        // SAFETY: Consume the retained Swift object exactly once, including
        // cancelled and abandoned sessions. Out parameters live for this call.
        dest.pid = unsafe { ggg_ding_end(receiver, &mut dest.number, &mut dest.x, &mut dest.y) };
        (dest.pid > 0).then_some(dest)
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.finish();
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GGGclipDragSource"]
    #[ivars = Completion]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operation(&self, _: &NSDraggingSession, _: NSDraggingContext) -> NSDragOperation {
            // Native editors can request Generic for an insertion. Never
            // offer Move or Delete, which could remove a source file.
            NSDragOperation::Copy | NSDragOperation::Generic
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _: &NSDraggingSession, _: NSPoint, operation: NSDragOperation) {
            let destination = self.ivars().finish();
            if let Some(done) = self.ivars().done.take() {
                done(outcome(operation, destination));
            }
        }
    }
);

fn outcome(operation: NSDragOperation, destination: Option<Destination>) -> Outcome {
    match destination {
        Some(target) if operation == NSDragOperation::Copy => Outcome::DingTalk(target),
        _ => Outcome::Native(!operation.is_empty()),
    }
}

type Writer = Retained<ProtocolObject<dyn NSPasteboardWriting>>;

fn file_writer(path: std::path::PathBuf) -> Result<Writer> {
    let url = NSURL::from_file_path(path).context("拖动文件路径无效")?;
    Ok(ProtocolObject::from_retained(url))
}

fn writers(payload: Payload) -> Result<Vec<Writer>> {
    match payload {
        Payload::Text(detail) => writers(detail.into()),
        Payload::File(path) => Ok(vec![file_writer(path)?]),
        Payload::Files(paths) => paths.into_iter().map(file_writer).collect(),
        Payload::Data(formats) => {
            let item = NSPasteboardItem::new();
            for (kind, bytes) in formats {
                ensure!(
                    item.setData_forType(&NSData::from_vec(bytes), &NSString::from_str(kind)),
                    "无法准备拖动格式 {kind}"
                );
            }
            Ok(vec![ProtocolObject::from_retained(item)])
        }
    }
}

// The WebView measures from the top left. AppKit uses the source view's
// coordinate system, which may have its origin at either left corner.
fn frame(cursor: NSPoint, flipped: bool, size: NSSize, grab: NSPoint) -> NSRect {
    let dy = if flipped {
        grab.y
    } else {
        size.height - grab.y
    };
    NSRect::new(NSPoint::new(cursor.x - grab.x, cursor.y - dy), size)
}

pub(super) fn start(
    window: &tauri::WebviewWindow,
    payload: Payload,
    preview: RenderedCard,
    has_input: bool,
    done: impl FnOnce(Outcome) + 'static,
) -> Result<()> {
    let mtm = MainThreadMarker::new().context("请从主线程开始拖动")?;
    // SAFETY: Tauri owns the live NSWindow for this call on the main thread.
    let window = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    let view = window.contentView().context("拖动窗口不可用")?;
    let writers = writers(payload)?;
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::from_vec(preview.png))
        .context("无法创建拖动卡片")?;
    let size = NSSize::new(preview.width, preview.height);
    let grab = NSPoint::new(preview.offset_x, preview.offset_y);
    image.setSize(size);

    // Preparation is asynchronous. Anchor both the drag event and the card
    // to the same live mouse sample, even when it is outside the window.
    let location = window.mouseLocationOutsideOfEventStream();
    let cursor = view.convertPoint_fromView(location, None);
    let rect = frame(cursor, view.isFlipped(), size, grab);
    // Each URL needs its own pasteboard writer. Draw the stack once, even
    // when AppKit is handing several real files to the receiving window.
    let items: Vec<_> = writers
        .iter()
        .enumerate()
        .map(|(index, writer)| {
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            // SAFETY: NSImage is a supported component and nil hides extra items.
            unsafe {
                if index == 0 {
                    item.setDraggingFrame_contents(rect, Some(&image));
                } else {
                    item.setDraggingFrame_contents(rect, None);
                }
            }
            item
        })
        .collect();
    let timestamp = window.currentEvent().map_or(0.0, |event| event.timestamp());
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged, location, NSEventModifierFlags::empty(),
        timestamp, window.windowNumber(), None, 0, 1, 1.0,
    ).context("无法创建拖动事件")?;

    let source = DragSource::alloc(mtm).set_ivars(Completion {
        done: Cell::new(Some(Box::new(done))),
        receiver: Cell::new(std::ptr::null_mut()),
    });
    // SAFETY: DragSource has initialized its ivars and directly subclasses NSObject.
    let source: Retained<DragSource> = unsafe { msg_send![super(source), init] };
    if has_input {
        // SAFETY: Swift uses this address solely as a source identity for
        // this drag, never dereferencing it. Images and files stay native.
        let receiver = unsafe { ggg_ding_begin(Retained::as_ptr(&source).cast()) };
        source.ivars().receiver.set(receiver);
    }
    let session = view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&items),
        &event,
        ProtocolObject::from_ref(&*source),
    );
    session.setDraggingFormation(NSDraggingFormation::None);
    session.setAnimatesToStartingPositionsOnCancelOrFail(false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_committed_local_copy_can_trigger_dingtalk_input() {
        let dest = Some(Destination {
            pid: 12,
            ..Default::default()
        });
        for target in [dest, None] {
            assert!(matches!(
                outcome(NSDragOperation::empty(), target),
                Outcome::Native(false)
            ));
            assert!(matches!(
                outcome(NSDragOperation::Generic, target),
                Outcome::Native(true)
            ));
        }
        assert!(matches!(
            outcome(NSDragOperation::Copy, None),
            Outcome::Native(true)
        ));
        assert!(matches!(
            outcome(NSDragOperation::Copy, dest),
            Outcome::DingTalk(Destination { pid: 12, .. })
        ));
    }

    #[test]
    fn private_drag_board_offers_both_rich_text_and_ordered_file_urls() -> Result<()> {
        use crate::selection::Part;
        use objc2_app_kit::NSPasteboard;

        // Never access the user's general board or a live drag session.
        let board = NSPasteboard::pasteboardWithUniqueName();
        let dir = tempfile::tempdir()?;
        let png = include_bytes!("../../icons/status.png");
        let export = super::super::merged_drag(
            vec![
                Part::Text("测试".into()),
                Part::Image(png.to_vec()),
                Part::Text("三".into()),
            ],
            dir.path(),
        )?;
        let items = writers(export.payload)?;
        assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
        let value = |ty| {
            board
                .stringForType(&NSString::from_str(ty))
                .unwrap()
                .to_string()
        };
        assert!(value("public.html").contains("<img src=\"data:image/png;base64,"));
        assert_eq!(
            value("public.utf8-plain-text"),
            format!("测试\n{}\n三", export.temporary[0].display())
        );
        board.clearContents();
        let paths = ["甲 & 乙.png", "第三张.png"].map(|name| dir.path().join(name));
        for path in &paths {
            std::fs::write(path, png)?;
        }
        let items = writers(Payload::Files(paths.to_vec()))?;
        assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
        let items = board.pasteboardItems().unwrap();
        assert_eq!(items.len(), 2);
        for (item, path) in items.iter().zip(paths) {
            let url = item
                .stringForType(&NSString::from_str("public.file-url"))
                .unwrap();
            assert_eq!(
                url::Url::parse(&url.to_string())?.to_file_path().unwrap(),
                path
            );
        }
        // SAFETY: this is our private, uniquely named pasteboard.
        unsafe {
            let _: () = objc2::msg_send![&*board, releaseGlobally];
        }
        Ok(())
    }

    #[test]
    fn drag_frame_keeps_original_grab_point_outside_the_window() {
        let cursor = NSPoint::new(-36.5, 480.25);
        let size = NSSize::new(243.5, 132.25);
        for grab in [
            NSPoint::new(0.0, 0.0),
            NSPoint::new(27.25, 15.5),
            NSPoint::new(size.width, size.height),
        ] {
            for flipped in [false, true] {
                let rect = frame(cursor, flipped, size, grab);
                assert_eq!(rect.size, size);
                assert_eq!(rect.origin.x + grab.x, cursor.x);
                if flipped {
                    assert_eq!(rect.origin.y + grab.y, cursor.y);
                } else {
                    assert_eq!(rect.origin.y + rect.size.height - grab.y, cursor.y);
                }
            }
        }
    }
}
