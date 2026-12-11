use crate::{
    config::{CompatibilityConfig, Settings},
    control::{ChannelState, cool_complete, ramp},
    hardware::{Hardware, Sample},
};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub sample: Option<Sample>,
    pub targets: Vec<i32>,
    pub levels: Vec<usize>,
    pub active: Option<String>,
    pub mode: String,
    pub error: Option<String>,
    pub force: bool,
    pub description: String,
}

#[derive(Clone, Default)]
pub struct TrayPresets {
    pub names: Vec<String>,
    pub active: Option<String>,
    pub automatic: bool,
    pub pinned: bool,
}

pub enum Command {
    PinPreset(Option<String>),
    ResumeMatching,
    Settings(Settings),
    Select(Option<String>),
    Takeover(bool),
    Force { enabled: bool, request_id: u64 },
    AutoSwitch(bool),
    Suspend,
    Resume,
    TestConnection(CompatibilityConfig, Sender<crate::config::Result<String>>),
    Retry,
    Exit,
}
pub enum Event {
    Control(String),
    Sample(Option<Sample>),
    Snapshot(Snapshot),
    ConnectionFailed(String),
    CoolingDone(u64),
    Stopped(std::result::Result<(), String>),
}
pub struct Worker {
    pub tx: Sender<Command>,
    pub rx: Receiver<Event>,
    pub tray_presets: std::sync::Arc<std::sync::Mutex<TrayPresets>>,
    join: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub fn start(settings: Settings, demo: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let tray_presets = std::sync::Arc::default();
        let menu = std::sync::Arc::clone(&tray_presets);
        let join = thread::spawn(move || {
            let initial = open(demo, &settings.compatibility);
            run(settings, initial, rx, etx, menu)
        });
        Self {
            tx,
            rx: erx,
            tray_presets,
            join: Some(join),
        }
    }
    pub fn join(&mut self) {
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
fn open(
    demo: bool,
    compatibility: &CompatibilityConfig,
) -> std::result::Result<Box<dyn Hardware>, String> {
    if demo {
        Ok(Box::new(crate::hardware::Demo::default()))
    } else {
        let (hardware, _) = crate::hardware::Insyde::connect(compatibility)?;
        Ok(Box::new(hardware))
    }
}
fn sample_with_retry(
    h: &mut dyn Hardware,
    previous: Option<&Sample>,
) -> crate::config::Result<Sample> {
    let sample = h.sample()?;
    let jump = previous.is_some_and(|old| {
        old.channels
            .iter()
            .zip(&sample.channels)
            .any(|(a, b)| (a.temperature - b.temperature).abs() > 30)
    });
    if jump {
        thread::sleep(Duration::from_secs(1));
        h.sample()
    } else {
        Ok(sample)
    }
}
fn run(
    mut settings: Settings,
    initial: std::result::Result<Box<dyn Hardware>, String>,
    rx: Receiver<Command>,
    tx: Sender<Event>,
    menu: std::sync::Arc<std::sync::Mutex<TrayPresets>>,
) {
    let mut hardware = None;
    let mut error = None;
    let demo = initial
        .as_ref()
        .is_ok_and(|h| h.description().contains("演示模式"));
    match initial {
        Ok(h) => hardware = Some(h),
        Err(e) => {
            let _ = tx.send(Event::ConnectionFailed(e.clone()));
            error = Some(e);
        }
    }
    let mut pinned = false;
    let mut refresh_menu = true;
    let mut active: Option<String> = None;
    let mut cfg = settings.global.clone();
    let mut states = [ChannelState::default(); 2];
    let mut force = false;
    let mut force_request_id = 0;
    let mut owned = false;
    let mut suspended = false;
    let mut fault = false;
    let mut sample: Option<Sample> = None;
    let mut targets = vec![];
    let mut output = vec![];
    let mut last_written = vec![];
    let mut correction_pending = false;
    let mut pending = None;
    let mut next_sample = Instant::now();
    let mut next_scan = Instant::now();
    let mut next_restore = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    loop {
        let cmd = match pending
            .take()
            .map_or_else(|| rx.recv_timeout(Duration::from_millis(100)), Ok)
        {
            Ok(c) => Some(c),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => Some(Command::Exit),
        };
        let mut selected = false;
        let mut changed = false;
        if let Some(cmd) = cmd {
            match cmd {
                Command::Exit => {
                    let result = if owned {
                        hardware.as_mut().map_or(Ok(()), |h| h.automatic())
                    } else {
                        Ok(())
                    };
                    let _ = tx.send(Event::Stopped(result));
                    return;
                }
                Command::Settings(s) => {
                    settings = s;
                    if active
                        .as_ref()
                        .is_some_and(|a| !settings.presets.iter().any(|p| &p.name == a))
                    {
                        active = None;
                        pinned = false;
                    }
                    selected = true;
                }
                Command::PinPreset(name) => {
                    if name
                        .as_ref()
                        .is_none_or(|n| settings.presets.iter().any(|p| &p.name == n))
                    {
                        active = name;
                        pinned = true;
                        selected = true;
                    }
                }
                Command::ResumeMatching => {
                    pinned = false;
                    refresh_menu = true;
                    next_scan = Instant::now();
                }
                Command::Select(a) => {
                    pinned = false;
                    active = a;
                    selected = true;
                }
                Command::Takeover(v) => {
                    cfg.take_over = v;
                    fault = false;
                    changed = true;
                }
                Command::Force {
                    enabled,
                    request_id,
                } => {
                    if force != enabled {
                        let _ = tx.send(Event::Control(
                            if enabled {
                                "强制冷却启动"
                            } else {
                                "强制冷却取消"
                            }
                            .into(),
                        ));
                    }
                    force = enabled;
                    force_request_id = request_id;
                    fault = false;
                    changed = true;
                }
                Command::AutoSwitch(v) => {
                    pinned = false;
                    refresh_menu = true;
                    settings.auto_switch = v;
                    next_scan = Instant::now();
                }
                Command::Suspend => {
                    suspended = true;
                    sample = None;
                    if owned {
                        match hardware.as_mut().unwrap().automatic() {
                            Ok(()) => owned = false,
                            Err(e) => error = Some(e),
                        }
                    }
                }
                Command::Resume => {
                    suspended = false;
                    changed = true;
                    sample = None;
                }
                Command::TestConnection(compatibility, reply) => {
                    let result = if demo {
                        Err("演示模式使用模拟硬件。".into())
                    } else {
                        crate::hardware::Insyde::connect(&compatibility)
                            .map(|(hardware, sample)| hardware.connection_report(&sample))
                    };
                    let _ = reply.send(result);
                }
                Command::Retry => {
                    if !owned {
                        match open(demo, &settings.compatibility) {
                            Ok(h) => {
                                hardware = Some(h);
                                error = None;
                                fault = false;
                                changed = true
                            }
                            Err(e) => {
                                let _ = tx.send(Event::ConnectionFailed(e.clone()));
                                error = Some(e);
                            }
                        }
                    }
                }
            }
        }
        if settings.auto_switch && !pinned && Instant::now() >= next_scan && !suspended {
            next_scan = Instant::now() + Duration::from_millis(500);
            match crate::platform::processes() {
                Ok(names) => {
                    let power = crate::platform::power_source();
                    let a = settings
                        .presets
                        .iter()
                        .find(|p| p.matches(&names, power))
                        .map(|p| p.name.clone());
                    if a != active {
                        active = a;
                        selected = true;
                    }
                }
                Err(e) => error = Some(e),
            }
        }
        if selected || refresh_menu {
            let mut menu = menu.lock().unwrap();
            if active != menu.active {
                let _ = tx.send(Event::Control(format!(
                    "切换至 {}",
                    active.as_deref().unwrap_or("全局配置")
                )));
            }
            *menu = TrayPresets {
                names: settings.presets.iter().map(|p| p.name.clone()).collect(),
                active: active.clone(),
                automatic: settings.auto_switch,
                pinned,
            };
            refresh_menu = false;
        }
        if selected {
            let desired = active
                .as_ref()
                .and_then(|a| settings.presets.iter().find(|p| &p.name == a))
                .map(|p| p.control.clone())
                .unwrap_or_else(|| settings.global.clone());
            if desired != cfg {
                cfg = desired;
                changed = true;
                fault = false;
            }
        }
        if changed {
            states = [ChannelState::default(); 2];
            next_sample = Instant::now();
            correction_pending = false;
            output.clear();
            last_written.clear();
        }
        if !suspended && Instant::now() >= next_sample {
            next_sample = Instant::now() + Duration::from_secs_f64(cfg.update_interval);
            if let Some(h) = hardware.as_deref_mut() {
                match sample_with_retry(h, sample.as_ref()) {
                    Ok(s) => {
                        if force
                            && cool_complete(
                                &s.channels.iter().map(|c| c.temperature).collect::<Vec<_>>(),
                                cfg.force_temp,
                            )
                        {
                            force = false;
                            let _ = tx.send(Event::Control("强制冷却完成".into()));
                            let _ = tx.send(Event::CoolingDone(force_request_id));
                        }
                        targets = s
                            .channels
                            .iter()
                            .take(2)
                            .enumerate()
                            .map(|(idx, c)| {
                                if force {
                                    95
                                } else {
                                    let curve = if idx == 0 {
                                        &cfg.cpu_curve
                                    } else {
                                        &cfg.gpu_curve
                                    };
                                    states[idx].evaluate(curve, c.temperature, &cfg)
                                }
                            })
                            .collect();
                        if s.channels.len() == 3 {
                            targets.push(targets[1]);
                        }
                        if output.len() != targets.len() {
                            output = s.channels.iter().map(|c| c.duty).collect();
                        }
                        // Readback, rather than only the last target, detects external CC changes.
                        if s.channels.iter().map(|c| c.duty).ne(output.iter().copied()) {
                            correction_pending |= !last_written.is_empty() && owned;
                            last_written.clear();
                        }
                        sample = Some(s);
                        if !fault {
                            error = None;
                        }
                    }
                    Err(e) => {
                        error = Some(e);
                        sample = None;
                        fault = true;
                    }
                }
            }
            let _ = tx.send(Event::Sample(sample.clone()));
        }
        if !suspended && let Some(h) = hardware.as_mut() {
            // Process newly queued commands before any actuator operation, including restore.
            if let Ok(c) = rx.try_recv() {
                pending = Some(c);
                continue;
            }
            let stale = sample.as_ref().is_none_or(|s| {
                s.at.elapsed() > Duration::from_secs_f64(cfg.update_interval + 3.0)
            });
            if (fault || stale || (!cfg.take_over && !force))
                && owned
                && Instant::now() >= next_restore
            {
                next_restore = Instant::now() + Duration::from_secs(2);
                match h.automatic() {
                    Ok(()) => {
                        owned = false;
                        correction_pending = false;
                        last_written.clear()
                    }
                    Err(e) => {
                        error = Some(e);
                        fault = true;
                    }
                }
            }
            if !fault && !stale && (cfg.take_over || force) {
                for (i, t) in targets.iter().enumerate() {
                    output[i] = if cfg.soft_control && !force {
                        ramp(output[i], *t)
                    } else {
                        *t
                    };
                }
                if output != last_written {
                    owned = true;
                    match h.write(&output) {
                        Ok(()) => {
                            last_written = output.clone();
                            if std::mem::take(&mut correction_pending) {
                                let _ =
                                    tx.send(Event::Control("读回占空比偏离，已重新写入".into()));
                            }
                        }
                        Err(e) => {
                            fault = true;
                            error = Some(match h.automatic() {
                                Ok(()) => {
                                    owned = false;
                                    e
                                }
                                Err(restore) => format!("{e}；{restore}"),
                            });
                        }
                    }
                }
            }
        }
        if last_emit.elapsed() >= Duration::from_millis(100) {
            last_emit = Instant::now();
            let mode = if suspended {
                "休眠暂停"
            } else if hardware.is_none() || fault {
                "不可用"
            } else if force {
                "强制冷却 95%"
            } else if cfg.take_over {
                "软件曲线"
            } else {
                "固件自动"
            };
            let _ = tx.send(Event::Snapshot(Snapshot {
                sample: sample.clone(),
                targets: targets.clone(),
                levels: states.iter().map(|s| s.level + 1).collect(),
                active: active.clone(),
                mode: mode.into(),
                error: error.clone(),
                force,
                description: hardware
                    .as_ref()
                    .map(|h| h.description())
                    .unwrap_or_default(),
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Reading;
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct State {
        writes: Vec<Vec<i32>>,
        restores: usize,
        temps: Vec<i32>,
        duties: Vec<i32>,
        samples_before_failure: Option<usize>,
        fail_control: bool,
    }
    struct Mock(Arc<Mutex<State>>);
    impl Hardware for Mock {
        fn sample(&mut self) -> Result<Sample, String> {
            let mut s = self.0.lock().unwrap();
            if let Some(remaining) = &mut s.samples_before_failure {
                if *remaining == 0 {
                    return Err("sample unavailable".into());
                }
                *remaining -= 1;
            }
            Ok(Sample {
                at: Instant::now(),
                channels: s
                    .temps
                    .iter()
                    .zip(&s.duties)
                    .map(|(t, d)| Reading {
                        temperature: *t,
                        duty: *d,
                        rpm: Some(2000),
                    })
                    .collect(),
            })
        }
        fn write(&mut self, d: &[i32]) -> Result<(), String> {
            let mut s = self.0.lock().unwrap();
            if s.fail_control {
                return Err("write failed".into());
            }
            s.duties = d.to_vec();
            s.writes.push(d.to_vec());
            Ok(())
        }
        fn automatic(&mut self) -> Result<(), String> {
            let mut s = self.0.lock().unwrap();
            s.restores += 1;
            if std::mem::take(&mut s.fail_control) {
                return Err("restore failed".into());
            }
            Ok(())
        }
        fn description(&self) -> String {
            "test".into()
        }
    }
    fn start(
        mut settings: Settings,
        temps: Vec<i32>,
    ) -> (
        Arc<Mutex<State>>,
        Sender<Command>,
        Receiver<Event>,
        thread::JoinHandle<()>,
    ) {
        settings.global.update_interval = 1.0;
        let state = Arc::new(Mutex::new(State {
            duties: vec![30; temps.len()],
            temps,
            ..State::default()
        }));
        let h = Box::new(Mock(state.clone()));
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let join = thread::spawn(move || run(settings, Ok(h), rx, etx, Default::default()));
        (state, tx, erx, join)
    }
    fn until(rx: &Receiver<Event>, predicate: impl Fn(&Event) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(200))
                && predicate(&e)
            {
                return;
            }
        }
        panic!("worker condition timed out")
    }
    fn stop(tx: Sender<Command>, rx: Receiver<Event>, join: thread::JoinHandle<()>) {
        tx.send(Command::Exit).unwrap();
        until(&rx, |e| matches!(e, Event::Stopped(Ok(()))));
        join.join().unwrap();
    }
    #[test]
    fn tray_pin_survives_matching_until_released() {
        let mut settings = Settings {
            auto_switch: true,
            ..Default::default()
        };
        for name in ["Game", "Fallback"] {
            settings.presets.push(crate::config::Preset {
                name: name.into(),
                process_pattern: "*".into(),
                power_source: None,
                control: settings.global.clone(),
            });
        }
        let (_, tx, rx, join) = start(settings, vec![60, 60]);
        let is_active = |event: &Event, name: Option<&str>| matches!(event, Event::Snapshot(s) if s.active.as_deref() == name);
        until(&rx, |e| is_active(e, Some("Game")));
        tx.send(Command::PinPreset(None)).unwrap();
        until(&rx, |e| is_active(e, None));
        let after_scan = Instant::now() + Duration::from_millis(650);
        until(&rx, |e| {
            if matches!(e, Event::Snapshot(_)) {
                assert!(is_active(e, None));
            }
            Instant::now() >= after_scan
        });
        tx.send(Command::ResumeMatching).unwrap();
        until(&rx, |e| is_active(e, Some("Game")));
        stop(tx, rx, join);
    }
    #[test]
    fn startup_and_retry_each_report_a_connection_failure_once() {
        let mut settings = Settings::default();
        settings.compatibility.dll_path = Some(
            std::env::current_exe()
                .unwrap()
                .with_extension("missing-dll"),
        );
        let (tx, rx) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let join = thread::spawn(move || {
            run(
                settings,
                Err("startup failure".into()),
                rx,
                events,
                Default::default(),
            )
        });

        assert!(matches!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::ConnectionFailed(error) if error == "startup failure"
        ));
        for _ in 0..2 {
            loop {
                match received.recv_timeout(Duration::from_secs(2)).unwrap() {
                    Event::Snapshot(snapshot) => {
                        assert_eq!(snapshot.mode, "不可用");
                        break;
                    }
                    Event::ConnectionFailed(error) => panic!("duplicate failure: {error}"),
                    _ => {}
                }
            }
        }
        tx.send(Command::Retry).unwrap();
        until(
            &received,
            |event| matches!(event, Event::ConnectionFailed(error) if error.contains("读取 DLL 失败")),
        );
        stop(tx, received, join);
    }
    #[test]
    fn sampling_events_include_failures_but_not_status_refreshes() {
        let (state, tx, rx, j) = start(Settings::default(), vec![50, 60]);
        until(&rx, |e| matches!(e, Event::Sample(Some(_))));
        state.lock().unwrap().samples_before_failure = Some(0);
        let deadline = Instant::now() + Duration::from_millis(350);
        let mut snapshots = 0;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Sample(_)) => panic!("status refresh advanced history"),
                Ok(Event::Snapshot(_)) => snapshots += 1,
                _ => {}
            }
        }
        assert!(snapshots > 0);
        until(&rx, |e| matches!(e, Event::Sample(None)));
        state.lock().unwrap().samples_before_failure = None;
        until(&rx, |e| matches!(e, Event::Sample(Some(_))));
        stop(tx, rx, j);
    }
    #[test]
    fn third_fan_follows_gpu_and_exit_restores() {
        let mut s = Settings::default();
        s.global.take_over = true;
        for p in &mut s.global.cpu_curve {
            p.duty = 35;
        }
        let (state, tx, rx, j) = start(s, vec![50, 60, 80]);
        until(
            &rx,
            |e| matches!(e,Event::Snapshot(s) if s.mode=="软件曲线"),
        );
        assert_eq!(state.lock().unwrap().writes[0], vec![35, 40, 40]);
        stop(tx, rx, j);
        assert_eq!(state.lock().unwrap().restores, 1);
    }
    #[test]
    fn sample_failure_returns_automatic_and_latches_fault() {
        let mut s = Settings::default();
        s.global.take_over = true;
        let (state, tx, rx, j) = start(s, vec![50, 60]);
        until(
            &rx,
            |e| matches!(e,Event::Snapshot(s) if s.mode=="软件曲线"),
        );
        {
            let mut s = state.lock().unwrap();
            s.temps[0] = 85;
            s.samples_before_failure = Some(1);
        }
        until(&rx, |e| {
            assert!(!matches!(e, Event::Sample(Some(s)) if s.channels[0].temperature == 85));
            matches!(e, Event::Sample(None))
        });
        until(
            &rx,
            |e| matches!(e,Event::Snapshot(s) if s.mode=="不可用"&&s.sample.is_none()),
        );
        assert_eq!(state.lock().unwrap().restores, 1);
        let writes = state.lock().unwrap().writes.len();
        state.lock().unwrap().samples_before_failure = None;
        until(
            &rx,
            |e| matches!(e,Event::Snapshot(s) if s.sample.is_some()),
        );
        assert_eq!(state.lock().unwrap().writes.len(), writes);
        stop(tx, rx, j);
    }
    #[test]
    fn failed_write_and_restore_report_both_errors_and_retry_restore() {
        let mut s = Settings::default();
        s.global.take_over = true;
        let (state, tx, rx, j) = start(s, vec![60, 60]);
        until(
            &rx,
            |e| matches!(e, Event::Snapshot(s) if s.mode == "软件曲线"),
        );
        {
            let mut s = state.lock().unwrap();
            s.duties[0] = 55;
            s.fail_control = true;
        }
        until(
            &rx,
            |e| matches!(e, Event::Snapshot(s) if s.error.as_deref() == Some("write failed；restore failed")),
        );
        until(&rx, |_| state.lock().unwrap().restores == 2);
        stop(tx, rx, j);
        assert_eq!(state.lock().unwrap().restores, 2);
    }
    #[test]
    fn readback_detects_external_override_after_target_is_stable() {
        let mut s = Settings::default();
        s.global.take_over = true;
        s.global.soft_control = true;
        let (state, tx, rx, j) = start(s, vec![60, 60]);
        until(&rx, |_| state.lock().unwrap().duties == vec![40, 40]);
        let count = state.lock().unwrap().writes.len();
        state.lock().unwrap().duties = vec![55, 55];
        until(
            &rx,
            |e| matches!(e, Event::Control(message) if message == "读回占空比偏离，已重新写入"),
        );
        assert!(state.lock().unwrap().writes.len() > count);
        assert_eq!(state.lock().unwrap().duties, vec![40, 40]);
        stop(tx, rx, j);
    }
    #[test]
    fn forced_cooling_overrides_takeover_and_reports_the_completed_request() {
        let (state, tx, rx, j) = start(Settings::default(), vec![60, 60]);
        tx.send(Command::Force {
            enabled: true,
            request_id: 1,
        })
        .unwrap();
        until(&rx, |e| matches!(e, Event::Snapshot(s) if s.force));
        assert_eq!(state.lock().unwrap().duties, vec![95, 95]);
        tx.send(Command::Force {
            enabled: false,
            request_id: 2,
        })
        .unwrap();
        until(&rx, |e| matches!(e, Event::Snapshot(s) if !s.force));
        assert_eq!(state.lock().unwrap().restores, 1);
        tx.send(Command::Force {
            enabled: true,
            request_id: 3,
        })
        .unwrap();
        until(&rx, |e| matches!(e, Event::Snapshot(s) if s.force));
        state.lock().unwrap().temps = vec![49, 49];
        until(&rx, |e| matches!(e, Event::CoolingDone(3)));
        until(&rx, |e| {
            matches!(e, Event::Snapshot(s) if s.mode == "固件自动")
                && state.lock().unwrap().restores == 2
        });
        stop(tx, rx, j);
    }
    #[test]
    fn cancel_queued_during_sampling_prevents_stale_write() {
        struct Blocking {
            inner: Mock,
            ready: Option<Sender<()>>,
            release: Receiver<()>,
        }
        impl Hardware for Blocking {
            fn sample(&mut self) -> Result<Sample, String> {
                if let Some(t) = self.ready.take() {
                    t.send(()).unwrap();
                    self.release.recv_timeout(Duration::from_secs(2)).unwrap();
                }
                self.inner.sample()
            }
            fn write(&mut self, d: &[i32]) -> Result<(), String> {
                self.inner.write(d)
            }
            fn automatic(&mut self) -> Result<(), String> {
                self.inner.automatic()
            }
            fn description(&self) -> String {
                "blocking test".into()
            }
        }
        let state = Arc::new(Mutex::new(State {
            temps: vec![60, 60],
            duties: vec![30, 30],
            ..State::default()
        }));
        let (ready_tx, ready_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let h = Blocking {
            inner: Mock(state.clone()),
            ready: Some(ready_tx),
            release: release_rx,
        };
        let mut settings = Settings::default();
        settings.global.take_over = true;
        let j = thread::spawn(move || run(settings, Ok(Box::new(h)), rx, etx, Default::default()));
        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        tx.send(Command::Takeover(false)).unwrap();
        release_tx.send(()).unwrap();
        until(
            &erx,
            |e| matches!(e,Event::Snapshot(s) if s.mode=="固件自动"),
        );
        assert!(state.lock().unwrap().writes.is_empty());
        stop(tx, erx, j);
    }
}
