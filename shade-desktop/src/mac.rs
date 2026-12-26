//! What only macOS can do for us: notifications, and recording and playing voice messages.
#[cfg(target_os = "macos")]
mod real {
    use block2::RcBlock;
    use objc2::{AnyThread, define_class, msg_send, rc::Retained, runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject}};
    use objc2_avf_audio::{AVAudioApplication, AVAudioPlayer, AVAudioRecorder};
    use objc2_foundation::{NSArray, NSBundle, NSData, NSDictionary, NSError, NSNumber, NSSet, NSString, NSURL};
    use objc2_user_notifications::*;
    use std::{path::PathBuf, sync::OnceLock};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

    /// A click on a notification, or an answer typed into it.
    pub struct Answer { pub room: String, pub text: Option<String>, pub act: super::Act }
    static ANSWERS: OnceLock<UnboundedSender<Answer>> = OnceLock::new();

    define_class!(
        // SAFETY: a plain object without state. Its one method may be called from any thread
        #[unsafe(super(NSObject))]
        #[name = "ShadeAnswers"]
        struct Ears;
        unsafe impl NSObjectProtocol for Ears {}
        unsafe impl UNUserNotificationCenterDelegate for Ears {
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn heard(&self, _: &UNUserNotificationCenter, got: &UNNotificationResponse, done: &block2::DynBlock<dyn Fn()>) {
                let room = got.notification().request().content().threadIdentifier().to_string();
                let text = got.downcast_ref::<UNTextInputNotificationResponse>().map(|t| t.userText().to_string());
                // Swiping one away is not an answer
                let what = got.actionIdentifier().to_string();
                let away = what.ends_with("DismissActionIdentifier");
                let act = match &*what { "take" => super::Act::Take, "drop" => super::Act::Drop, _ => super::Act::Open };
                if !away && !room.is_empty() && let Some(tell) = ANSWERS.get() { let _ = tell.send(Answer { room, text, act }); }
                done.call(());
            }
        }
    );
    impl Ears { fn new() -> Retained<Self> { unsafe { msg_send![super(Self::alloc().set_ivars(())), init] } } }

    /// Listens for answers to notifications. None without a bundle, or when somebody already listens.
    pub fn answers() -> Option<UnboundedReceiver<Answer>> {
        let c = center()?;
        let (tell, hear) = unbounded_channel();
        ANSWERS.set(tell).ok()?;
        let ears = Ears::new();
        c.setDelegate(Some(ProtocolObject::from_ref(&*ears)));
        // The centre does not keep it, and it is needed for as long as Shade runs
        std::mem::forget(ears);
        c.setNotificationCategories(&NSSet::from_retained_slice(&[replies(), answers_call()]));
        Some(hear)
    }
    /// Notifications of this kind have a box to answer in.
    fn replies() -> Retained<UNNotificationCategory> {
        let s = NSString::from_str;
        let reply = UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(&s("reply"), &s("Reply"), UNNotificationActionOptions::empty(), &s("Send"), &s("Message"));
        let reply: Retained<UNNotificationAction> = reply.into_super();
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(&s("chat"), &NSArray::from_retained_slice(&[reply]), &NSArray::new(), UNNotificationCategoryOptions::empty())
    }

    /// Somebody calling can be answered or declined without looking for the window.
    fn answers_call() -> Retained<UNNotificationCategory> {
        let s = NSString::from_str;
        let act = |id: &str, title: &str, how| UNNotificationAction::actionWithIdentifier_title_options(&s(id), &s(title), how);
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(&s("call"), &NSArray::from_retained_slice(&[act("take", "Answer", UNNotificationActionOptions::Foreground), act("drop", "Decline", UNNotificationActionOptions::empty())]), &NSArray::new(), UNNotificationCategoryOptions::empty())
    }
    pub fn ringing(room: &str, title: &str, answer: bool) {
        let Some(c) = center() else { return };
        let words = UNMutableNotificationContent::new();
        words.setTitle(&NSString::from_str(title));
        words.setBody(&NSString::from_str("Calling you"));
        words.setThreadIdentifier(&NSString::from_str(room));
        if answer { words.setCategoryIdentifier(&NSString::from_str("call")); }
        c.addNotificationRequest_withCompletionHandler(&UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str("ringing"), &words, None), None);
    }
    /// Nobody is ringing any more.
    pub fn rung() { if let Some(c) = center() { c.removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&[NSString::from_str("ringing")])); } }

    /// Starts one sound over and over, or stops it. Only from the window's own thread.
    pub fn ring(what: Option<super::Ring>) {
        thread_local! { static ON: std::cell::RefCell<Option<(super::Ring, Option<Sound>)>> = const { std::cell::RefCell::new(None) }; }
        ON.with_borrow_mut(|on| {
            if on.as_ref().map(|o| o.0) == what { return; }
            if let Some((_, Some(s))) = on.take() { unsafe { s.0.stop(); } }
            *on = what.map(|w| {
                // The Mac's own ringtone, played from where macOS keeps it
                let data = match w { super::Ring::Tone => Some(super::tone()), super::Ring::Bell => ["/System/Library/PrivateFrameworks/ToneLibrary.framework/Versions/A/Resources/Ringtones/Opening.m4r", "/System/Library/Sounds/Glass.aiff"].iter().find_map(|f| std::fs::read(f).ok()) };
                let sound = data.and_then(|d| Sound::new(&d));
                if let Some(s) = &sound { unsafe { s.0.setNumberOfLoops(-1); } s.play(); }
                (w, sound)
            });
        });
    }

    /// Notifications only exist for an app with its own bundle. Asking without one crashes.
    fn center() -> Option<Retained<UNUserNotificationCenter>> { NSBundle::mainBundle().bundleIdentifier().map(|_| UNUserNotificationCenter::currentNotificationCenter()) }

    pub fn ask_to_notify() {
        let Some(c) = center() else { return };
        c.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &RcBlock::new(|_: Bool, _: *mut NSError| {}));
    }
    /// `answer` is whether it can be replied to without opening Shade.
    pub fn notify(room: &str, title: &str, text: &str, loud: bool, answer: bool) {
        let Some(c) = center() else { return };
        let words = UNMutableNotificationContent::new();
        words.setTitle(&NSString::from_str(title));
        words.setBody(&NSString::from_str(&text.chars().take(200).collect::<String>()));
        words.setThreadIdentifier(&NSString::from_str(room));
        if answer { words.setCategoryIdentifier(&NSString::from_str("chat")); }
        if loud { words.setSound(Some(&UNNotificationSound::defaultSound())); }
        let id = format!("{room}-{}", crate::engine::now());
        c.addNotificationRequest_withCompletionHandler(&UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&id), &words, None), None);
    }

    /// Touch ID, a watch, or the Mac's password. A Mac without a password has nothing to ask.
    pub async fn prove(why: &str) -> bool {
        use objc2_local_authentication::{LAContext, LAPolicy};
        let (tell, answer) = tokio::sync::oneshot::channel();
        {
            // SAFETY: plain calls on an object made here. The block is copied, and answers once
            unsafe {
                let context = LAContext::new();
                if context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication).is_err() { return true; }
                let tell = std::sync::Mutex::new(Some(tell));
                let keep = context.clone();
                let done = RcBlock::new(move |ok: Bool, _: *mut NSError| { let _ = &keep; if let Ok(mut t) = tell.lock() && let Some(t) = t.take() { let _ = t.send(ok.as_bool()); } });
                context.evaluatePolicy_localizedReason_reply(LAPolicy::DeviceOwnerAuthentication, &NSString::from_str(why), &done);
            }
        }
        answer.await.unwrap_or(false)
    }

    /// Whether Shade may listen, asking the first time.
    pub async fn may_record() -> bool {
        // Before macOS 14 the question comes by itself when the recording starts
        if NSBundle::mainBundle().bundleIdentifier().is_none() || AnyClass::get(c"AVAudioApplication").is_none() { return true; }
        let (tell, answer) = tokio::sync::oneshot::channel();
        {
            let tell = std::sync::Mutex::new(Some(tell));
            let done = RcBlock::new(move |ok: Bool| if let Ok(mut t) = tell.lock() && let Some(t) = t.take() { let _ = t.send(ok.as_bool()); });
            // SAFETY: the block is copied, and answers once
            unsafe { AVAudioApplication::requestRecordPermissionWithCompletionHandler(&done); }
        }
        answer.await.unwrap_or(false)
    }

    /// A voice message being recorded. macOS only records to a file, so there is one until this is dropped.
    pub struct Recorder { tape: Retained<AVAudioRecorder>, file: PathBuf }
    impl Recorder {
        pub fn start() -> Option<Self> {
            let new = Self::ready()?;
            unsafe { new.tape.setMeteringEnabled(true); if !new.tape.record() { return None; } }
            Some(new)
        }
        /// Set up, but not listening yet.
        fn ready() -> Option<Self> {
            let mut name = [0u8; 12];
            getrandom::fill(&mut name).ok()?;
            let file = std::env::temp_dir().join(format!("shade-voice-{}.m4a", hex::encode(name)));
            let n = |v: i32| -> Retained<AnyObject> { NSNumber::new_i32(v).into_super().into_super().into_super() };
            // AAC, the same as the phone records
            let how = NSDictionary::from_retained_objects(&[&*NSString::from_str("AVFormatIDKey"), &*NSString::from_str("AVSampleRateKey"), &*NSString::from_str("AVNumberOfChannelsKey"), &*NSString::from_str("AVEncoderBitRateKey")], &[n(0x6161_6320), n(44_100), n(1), n(64_000)]);
            // SAFETY: the settings are the ones the recorder knows, with numbers in them
            let tape = unsafe { AVAudioRecorder::initWithURL_settings_error(AVAudioRecorder::alloc(), &NSURL::fileURLWithPath(&NSString::from_str(file.to_str()?)), &how) }.ok()?;
            Some(Self { tape, file })
        }
        /// How loud it is now, 0 to 100, on the same scale as the phone.
        pub fn level(&self) -> u8 { unsafe { self.tape.updateMeters(); (10f32.powf(self.tape.peakPowerForChannel(0) / 40.) * 100.).clamp(0., 100.) as u8 } }
        pub fn secs(&self) -> f64 { unsafe { self.tape.currentTime() } }
        pub fn finish(self) -> Option<Vec<u8>> { unsafe { self.tape.stop(); } std::fs::read(&self.file).ok().filter(|d| !d.is_empty()) }
    }
    impl Drop for Recorder { fn drop(&mut self) { unsafe { self.tape.stop(); } let _ = std::fs::remove_file(&self.file); } }
    #[cfg(test)]
    pub fn check() -> bool {
        use objc2::ClassType;
        let ears = Ears::new();
        let hears: Bool = unsafe { msg_send![&*ears, respondsToSelector: objc2::sel!(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:)] };
        let set = Recorder::ready().is_some();
        hears.as_bool() && Ears::class().name() == c"ShadeAnswers" && replies().actions().count() == 1 && answers_call().actions().count() == 2 && Sound::new(&super::tone()).is_some() && set
    }
    /// Recordings left behind if Shade was stopped in the middle of one.
    pub fn tidy() {
        for f in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() { if f.file_name().to_str().is_some_and(|n| n.starts_with("shade-voice-") && n.ends_with(".m4a")) { let _ = std::fs::remove_file(f.path()); } }
    }

    #[derive(Clone, PartialEq)]
    pub struct Sound(Retained<AVAudioPlayer>);
    impl Sound {
        pub fn new(data: &[u8]) -> Option<Self> {
            // SAFETY: the player keeps its own hold on the data
            unsafe { AVAudioPlayer::initWithData_error(AVAudioPlayer::alloc(), &NSData::with_bytes(data)).ok().map(Self) }
        }
        pub fn play(&self) -> bool { unsafe { self.0.play() } }
        pub fn stop(&self) { unsafe { self.0.pause() } }
        /// How much has been heard, 0 to 1. None once it has ended.
        pub fn heard(&self) -> Option<f32> { unsafe { self.0.isPlaying().then(|| (self.0.currentTime() / self.0.duration().max(0.01)) as f32) } }
    }
}
/// What somebody did with a notification.
#[derive(Clone, Copy, PartialEq)]
pub enum Act { Open, Take, Drop }
/// Somebody is calling, or their side is ringing.
#[derive(Clone, Copy, PartialEq)]
pub enum Ring { Bell, Tone }
/// The tone of a phone that rings somewhere else: a second of sound in every five.
#[cfg(target_os = "macos")]
fn tone() -> Vec<u8> {
    const RATE: u32 = 8000;
    let body: Vec<u8> = (0..RATE * 5).flat_map(|n| {
        let t = n as f32 / RATE as f32;
        let soft = (t * 50.).min((1. - t) * 50.).clamp(0., 1.);
        (((t * 425. * std::f32::consts::TAU).sin() * soft * 2600.) as i16).to_le_bytes()
    }).collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + body.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
#[cfg(all(test, target_os = "macos"))]
mod tests {
    // None of this turns on the microphone or shows a notification
    #[test]
    fn macos_takes_our_settings() { assert!(super::real::check()); }
}
#[cfg(target_os = "macos")]
pub use real::*;

#[cfg(not(target_os = "macos"))]
mod none {
    pub fn ask_to_notify() {}
    pub async fn prove(_: &str) -> bool { true }
    pub fn notify(_: &str, _: &str, _: &str, _: bool, _: bool) {}
    pub struct Answer { pub room: String, pub text: Option<String>, pub act: super::Act }
    pub fn ringing(_: &str, _: &str, _: bool) {}
    pub fn rung() {}
    pub fn ring(_: Option<super::Ring>) {}
    pub fn answers() -> Option<tokio::sync::mpsc::UnboundedReceiver<Answer>> { None }
    pub async fn may_record() -> bool { false }
    pub struct Recorder;
    impl Recorder { pub fn start() -> Option<Self> { None } pub fn level(&self) -> u8 { 0 } pub fn secs(&self) -> f64 { 0. } pub fn finish(self) -> Option<Vec<u8>> { None } }
    pub fn tidy() {}
    #[derive(Clone, PartialEq)]
    pub struct Sound;
    impl Sound { pub fn new(_: &[u8]) -> Option<Self> { None } pub fn play(&self) -> bool { false } pub fn stop(&self) {} pub fn heard(&self) -> Option<f32> { None } }
}
#[cfg(not(target_os = "macos"))]
pub use none::*;

/// Tests never turn on the microphone: this one hears a made-up voice.
#[cfg(feature = "look")]
mod pretend {
    use std::time::Instant;
    pub async fn may_record() -> bool { true }
    pub fn ring(_: Option<super::Ring>) {}
    pub struct Recorder(Instant);
    impl Recorder {
        pub fn start() -> Option<Self> { Some(Self(Instant::now())) }
        pub fn level(&self) -> u8 { let t = self.secs() * 9.; (45. + 30. * t.sin() + 20. * (t * 2.7).sin()) as u8 }
        pub fn secs(&self) -> f64 { self.0.elapsed().as_secs_f64() }
        pub fn finish(self) -> Option<Vec<u8>> { Some(vec![7; 4000]) }
    }
}
#[cfg(feature = "look")]
pub use pretend::{Recorder, may_record, ring};
