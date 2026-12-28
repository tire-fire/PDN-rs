#![no_std]
#![no_main]
mod airlink;
mod effects;
mod fault;
mod net;
mod recovery;
mod storage;
mod verify;
use pdn_link::{
    journal::{Error, Journal, Stats},
    server::{Phase, Registration},
    service::Job,
    ui::{Controls, Ui, View},
    update::{Seed, FRAME},
};
fn millis() -> u32 {
    Instant::now().duration_since_epoch().as_millis() as u32
}
use embedded_hal::spi::SpiBus;
use esp_hal::{
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
    uart::{Config, Uart},
};
use esp_println::println;

use pdn_link::{node::Node, radio::Profile, Button};
// Use the IDF date format understood by comms-rewrite.
esp_bootloader_esp_idf::esp_app_desc!(
    env!("CARGO_PKG_VERSION"),
    env!("CARGO_PKG_NAME"),
    env!("PDN_BUILD_TIME"),
    env!("PDN_BUILD_DATE"),
    esp_bootloader_esp_idf::ESP_IDF_COMPATIBLE_VERSION,
    esp_bootloader_esp_idf::MMU_PAGE_SIZE,
    0,
    u16::MAX,
    esp_bootloader_esp_idf::SECURE_VERSION
);
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let _ = info;
    fault::reset(0, None)
}
#[esp_hal::main]
fn main() -> ! {
    let p =
        esp_hal::init(esp_hal::Config::default().with_cpu_clock(esp_hal::clock::CpuClock::max()));
    let fault_record = fault::take();
    use esp_hal::timer::timg::{MwdtStage, MwdtStageAction, TimerGroup};
    let mut watchdog = TimerGroup::new(p.TIMG1).wdt;
    watchdog.set_timeout(
        MwdtStage::Stage0,
        esp_hal::time::Duration::from_millis(30_000),
    );
    watchdog.set_stage_action(MwdtStage::Stage0, MwdtStageAction::ResetSystem);
    watchdog.enable();
    let mut store = storage::Store::new(p.FLASH);
    use pdn_link::update::BootMode;
    let mode = store
        .as_mut()
        .map_or(BootMode::Recovery, storage::Store::boot_mode);
    let mut trial = mode == BootMode::Trial;
    if !trial {
        watchdog.disable();
    }
    let input = InputConfig::default().with_pull(Pull::Up);
    let pins = [Input::new(p.GPIO15, input), Input::new(p.GPIO16, input)];
    let cfg = Config::default().with_baudrate(19200);
    let mut rx = [
        Uart::new(p.UART1, cfg)
            .unwrap()
            .with_rx(p.GPIO38)
            .with_tx(p.GPIO39),
        Uart::new(p.UART2, cfg)
            .unwrap()
            .with_rx(p.GPIO41)
            .with_tx(p.GPIO40),
    ];
    esp_alloc::heap_allocator!(size: 96 * 1024);
    esp_rtos::start(esp_hal::timer::timg::TimerGroup::new(p.TIMG0).timer0);
    fault::STARTED.store(true, core::sync::atomic::Ordering::Release);
    let mut wifi = esp_radio::wifi::WifiController::new(p.WIFI, Default::default()).unwrap();
    let (air, mut sender, receiver) = wifi.esp_now().split();
    let _ = airlink::pin(&mut wifi, &air);
    let mac = esp_hal::efuse::interface_mac_address(esp_hal::efuse::InterfaceMacAddress::Station);
    let hunter = !cfg!(feature = "bounty");

    effects::init!(fx, p);
    let mut ui = Ui::default();
    let rng = esp_hal::rng::Rng::new();

    let mut controls = Controls::default();
    let mut buttons = [Button::default(), Button::default()];
    let mut cs = Output::new(p.GPIO10, Level::High, OutputConfig::default());
    let mut dc = Output::new(p.GPIO9, Level::Low, OutputConfig::default());
    let mut rst = Output::new(p.GPIO14, Level::Low, OutputConfig::default());
    let mut spi = Spi::new(
        p.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(4)),
    )
    .unwrap()
    .with_sck(p.GPIO12)
    .with_mosi(p.GPIO11);
    let delay = Delay::new();
    delay.delay_millis(10);
    rst.set_high();
    delay.delay_millis(10);
    let mut write = |data: bool, bytes: &[u8]| {
        if data {
            dc.set_high()
        } else {
            dc.set_low()
        }
        cs.set_low();
        spi.write(bytes).unwrap();
        spi.flush().unwrap();
        cs.set_high();
    };
    write(
        false,
        &[
            0xae, 0xd5, 0x80, 0xa8, 63, 0xd3, 0, 0x40, 0x8d, 0x14, 0x20, 0, 0xa1, 0xc8, 0xda, 0x12,
            0x81, 0x60, 0xd9, 0xf1, 0xdb, 0x40, 0xa4, 0xa6,
        ],
    );

    let mut draw = |now: u32, v: View| {
        fx(ui.cues(now, v));
        if let Some(buf) = ui.render(v) {
            write(false, &[0x21, 0, 127, 0x22, 0, 7]);
            write(true, buf);
            write(false, &[0xaf]);
        }
    };
    if mode == BootMode::Recovery {
        println!("Storage metadata unreadable. Check partitions and restart.");
        draw(millis(), View::recovery());
        loop {
            delay.delay_millis(1000);
        }
    }
    let splash = millis();
    draw(splash, View::splash());
    let make_receiver = || {
        if mode == BootMode::Standalone {
            None
        } else {
            storage::receiver()
        }
    };
    let online = cfg!(feature = "online");
    let http = net::ClientQueue::new();
    let mut worker = core::pin::pin!(http.run(&mut wifi, &air));
    let tx = airlink::Tx::new();
    let mut tx_run = core::pin::pin!(tx.run(&air, &mut sender));
    let raw = esp_hal::system::reset_reason().map_or(0, |r| r as u8);
    let report = fault_record.report(raw, env!("CARGO_PKG_VERSION"));
    let mut recovery = store
        .as_mut()
        .and_then(|s| recovery::Recovery::start(s, report).ok());
    if recovery.is_none() && online {
        if let Some(report) = report {
            http.crash(&report, mac.as_bytes().try_into().unwrap());
        }
    }
    use esp_hal::usb::usb_serial_jtag::UsbSerialJtag;
    let mut usb = UsbSerialJtag::new(p.USB_DEVICE, p.GPIO20, p.GPIO19, Default::default()).ok();
    let mut reg = Registration::default();
    let mut firmware = make_receiver();
    let mut held = None;
    let mut seed: Option<Seed> = None;
    let mut playing = false;
    let mut log: Option<Journal> = None;
    let number = if online {
        u16::MAX
    } else {
        (if hunter { 9001 } else { 9002 }) + if cfg!(feature = "supporter") { 2 } else { 0 }
    };

    let mut node = Node::new(
        mac.as_bytes().try_into().unwrap(),
        Profile { number, hunter },
    );
    if !cfg!(feature = "legacy-roster") {
        node.use_cable_roster();
    }
    let mut seeds = [0; 12];
    rng.read(&mut seeds);
    node.seed_sequences(seeds);

    let mut old = None;
    let mut uploading = false;
    let mut retry = None;
    let mut pending = None;
    let start = millis();
    loop {
        let now = millis();
        if trial {
            if !pdn_link::update::trial_ready(start, now) {
                watchdog.feed()
            } else if store.as_mut().and_then(|s| s.confirm()).is_some() {
                trial = false;
                watchdog.disable();
            }
        }
        pdn_link::service::drive(worker.as_mut());
        let radio_ready = http.ready.get();
        if radio_ready {
            pdn_link::service::drive(tx_run.as_mut());
        }
        tx.complete(now, &mut node);
        let result = http.consume(&mut reg);
        if let (Some(r), Some(s)) = (&mut recovery, &mut store) {
            if let Some((job, ok)) = result {
                r.complete(s, now, job, ok);
            }
            let mut buf = [0; 64];
            if let Some(n) = usb.as_mut().and_then(|u| u.read_buffered(&mut buf).ok()) {
                r.serial(s, &buf[..n]);
            }
            if online && ((!playing && reg.phase == Phase::Pin) || node.game.state == 6) {
                r.pump(s, now, &http, mac.as_bytes().try_into().unwrap());
            }
        }
        if View::holding_splash(splash, now) {
            delay.delay_millis(2);
            continue;
        }
        if !playing && (!online || reg.phase == Phase::Ready) {
            let owner = reg.player.map_or_else(
                || {
                    let mut id = [0; 16];
                    id[..2].copy_from_slice(&number.to_le_bytes());
                    id
                },
                |player| player.id,
            );
            log = match store
                .as_mut()
                .and_then(|s| s.log())
                .ok_or(Error::Io)
                .and_then(|mut f| Journal::open(&mut f, owner))
            {
                Ok(j) => Some(j),
                Err(error) if online => {
                    reg.storage_failure(now, error);
                    continue;
                }
                Err(_) => None,
            };
            if let Some(player) = reg.player {
                node = Node::new(
                    mac.as_bytes().try_into().unwrap(),
                    Profile {
                        number,
                        hunter: player.hunter,
                    },
                );
                rng.read(&mut seeds);
                if !cfg!(feature = "legacy-roster") {
                    node.use_cable_roster();
                }
                node.seed_sequences(seeds);
                node.game = pdn_link::game::Game::registered(player.hunter, now);
                node.ring.set_name(&player.name);
                node.symbol = pdn_link::server::symbol(player.id);
                node.wire_id = player.legacy_id();
                node.wire_profile = Some(player.wire_profile());
            }
            // Scores and reaction times are one session, independent of queued records.
            if log.is_none() {
                println!("volatile bench session");
            }

            playing = true;
            uploading = online && log.as_ref().is_some_and(|j| j.count() > 0);
        }
        if let Some((Job::Upload(count), accepted)) = result {
            if let (Some(j), Some(mut f)) = (&mut log, store.as_mut().and_then(|s| s.log())) {
                let ok = accepted && j.ack(&mut f, count).is_ok();
                uploading = ok && j.count() > 0;
                if uploading {
                    node.game.upload_progress(now)
                } else {
                    node.game.upload_response(now, ok);
                    retry = if ok { None } else { Some(now) };
                }
            }
        }
        if let Some(j) = &log {
            node.game.records = j.count() as u8;
        }
        let full = node.game.state == 8
            && log.is_some()
            && node.game.records as usize == pdn_link::journal::LIMIT;
        if online && full && retry.is_none_or(|t| now.wrapping_sub(t) > 5000) {
            uploading = true;
        }
        node.blocked = !playing || full || (node.game.state == 8 && (uploading || http.busy()));
        let mut presses = 0;
        let mut click = [false; 2];
        for i in 0..2 {
            let edge = buttons[i].update(now, pins[i].is_low());
            click[i] = edge == Some(false);
            if playing && !node.blocked {
                presses += controls.button(node.game.state, i, edge);
            }
            let mut buf = [0; 64];
            match rx[i].read_buffered(&mut buf) {
                Ok(0) => (),
                Ok(n) => node.links.feed(i, now, &buf[..n]),
                Err(_) => node.links.reset_parser(i),
            }
        }
        if let Some(frames) = node.links.jack_frames(now) {
            for (port, h) in rx.iter_mut().zip(frames) {
                let mut rest = &h[..];
                while !rest.is_empty() {
                    match port.write(rest) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => rest = &rest[n..],
                    }
                }
            }
        }

        if !playing {
            let age = if pins[1].is_low() {
                now.wrapping_sub(*held.get_or_insert(now))
            } else {
                held = None;
                0
            };
            let prior = reg.phase;
            reg.tick(now, click[0], click[1], age);
            if prior == Phase::Pin && reg.phase != Phase::Pin {
                firmware = None;
                if reg.phase == Phase::Firmware
                    && cfg!(feature = "relay")
                    && option_env!("PDN_PASSWORD").is_none()
                {
                    seed = store
                        .as_mut()
                        .and_then(|s| s.running())
                        .and_then(|mut f| pdn_link::update::running_image(&mut f).ok())
                        .and_then(|(id, len)| Seed::new(now, id, len).ok());
                }
            }
            if reg.phase == Phase::Firmware && seed.is_none() {
                reg.phase = Phase::RelayUnavailable;
            }
            if reg.phase == Phase::Pin && prior != Phase::Pin {
                seed = None;
                firmware = make_receiver();
            }
            if reg.phase == Phase::Fetch {
                http.fetch(&mut reg);
            }
            if let Some(r) = &mut firmware {
                r.tick(now)
            }
            if radio_ready && tx.idle() {
                if let Some(src) = &mut seed {
                    let mut packet = [0; FRAME];
                    let next = store
                        .as_mut()
                        .and_then(|s| s.running())
                        .ok_or(Error::Io)
                        .and_then(|mut f| src.next(now, &mut f, &mut packet));
                    match next {
                        Ok(0) => {
                            seed = None;
                            reg.reset(now);
                            firmware = make_receiver();
                        }
                        Ok(n) => {
                            let _ = tx.send(now, [255; 6], &packet[..n]);
                        }
                        Err(_) => {
                            seed = None;
                            reg.phase = Phase::RelayUnavailable;
                        }
                    }
                }
            }
        }
        node.reception.begin_tick();
        for _ in 0..10 {
            if !radio_ready {
                break;
            }
            let Some(msg) = receiver.receive() else { break };
            if !node.reception.accept(
                msg.info.src_address,
                msg.info.rx_control.rssi,
                msg.data().len(),
            ) {
                continue;
            }
            if !playing && reg.accepts_firmware(trial) && msg.data().first() == Some(&16) {
                if let (Some(r), Some(st)) = (&mut firmware, &mut store) {
                    match st.receive(r, now, msg.data()) {
                        Some(false) => {}
                        Some(true) => {
                            firmware = None;
                            println!("authorized image staged");
                        }
                        None => {
                            r.refuse(now);
                            println!("update rejected");
                        }
                    }
                }
            } else {
                node.receive(now, msg.info.src_address, msg.data());
            }
        }
        let events = node.tick(
            now,
            presses,
            || {
                let mut bytes = [0; 16];
                rng.read(&mut bytes);
                bytes
            },
            |f| radio_ready && tx.send(now, f.to, f.data()),
        );
        if !playing {
            let progress = firmware.as_ref().map(|r| r.progress()).unwrap_or_default();
            draw(
                now,
                if progress.0 > 0 {
                    View::firmware(progress.0, progress.1)
                } else {
                    View::registration(&reg).animated(now)
                },
            );
            delay.delay_millis(2);
            continue;
        }
        if let Some(m) = node.completed() {
            let g = &node.game;
            pending = Some(m.pack(Stats {
                wins: g.wins,
                losses: g.losses,
                streak: g.streak,
            }));
        }
        if let (Some(e), Some(j), Some(mut f)) = (
            pending.as_ref(),
            log.as_mut(),
            store.as_mut().and_then(|s| s.log()),
        ) {
            match j.append(&mut f, e) {
                Ok(_) => {
                    pending = None;
                    node.game.records = j.count() as u8;
                }
                Err(pdn_link::journal::Error::Full) => {
                    uploading = online;
                }
                Err(_) => panic!("journal append failed"),
            }
        }
        let state = node.game.state;
        let view = controls.view(&node, number, now);
        draw(
            now,
            if full {
                View::full()
            } else if online {
                view.identified(node.wire_id)
            } else {
                view
            },
        );
        if old != Some(state) {
            println!(
                "{now} state {state} W={} L={} queued={}",
                node.game.wins, node.game.losses, node.game.records
            );
            old = Some(state);
        }

        if online {
            if state == 20 && events.upload {
                uploading = true;
                retry = None;
            }
            if uploading && !http.busy() {
                if let (Some(j), Some(mut f)) = (&log, store.as_mut().and_then(|s| s.log())) {
                    if http.upload(j, &mut f).is_none() {
                        uploading = false;
                        node.game.upload_response(now, j.count() == 0);
                        retry = Some(now);
                    }
                }
            }
        }
        delay.delay_millis(1);
    }
}
