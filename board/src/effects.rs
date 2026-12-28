// The timer and RMT group own the channels' borrows for the entire main loop.
use esp_hal::{gpio::Level, rmt::PulseCode};
pub(crate) fn encode(colors: &[[u8; 3]], buf: &mut [PulseCode]) {
    for (&[red, green, blue], bits) in colors.iter().zip(buf.as_chunks_mut::<24>().0) {
        let color = [green, red, blue];
        for (i, out) in bits.iter_mut().enumerate() {
            let high = if color[i / 8] & (128 >> (i % 8)) != 0 {
                9
            } else {
                3
            };
            *out = PulseCode::new(Level::High, high, Level::Low, 12 - high);
        }
    }
}
macro_rules! init {
    ($fx:ident,$p:ident) => {
        use esp_hal::{
            gpio::DriveMode,
            ledc::{
                channel::{self, ChannelHW, ChannelIFace},
                timer::{self, TimerIFace},
                LSGlobalClkSource, Ledc, LowSpeed,
            },
            rmt::{PulseCode, Rmt, RmtConfig, TxConfig},
        };
        let mut pwm = Ledc::new($p.LEDC);
        pwm.set_global_slow_clock(LSGlobalClkSource::APBClk);
        let mut clock = pwm.timer::<LowSpeed>(timer::Number::Timer0);
        clock
            .configure(timer::config::Config {
                duty: timer::config::Duty::Duty8Bit,
                clock_source: timer::LSClockSource::APBClk,
                frequency: esp_hal::time::Rate::from_khz(1),
            })
            .unwrap();
        let mut motor = pwm.channel(channel::Number::Channel0, $p.GPIO17);
        motor
            .configure(channel::config::Config {
                timer: &clock,
                duty_pct: 0,
                drive_mode: DriveMode::PushPull,
            })
            .unwrap();
        let group = Rmt::new($p.RMT, RmtConfig::default()).unwrap();
        let tx = TxConfig::default().with_tick_rate(esp_hal::time::Rate::from_mhz(10));
        let mut display = group
            .tx_channel($p.RMT_CH0, tx)
            .unwrap()
            .with_pin($p.GPIO13);
        let mut grip = group
            .tx_channel($p.RMT_CH1, tx)
            .unwrap()
            .with_pin($p.GPIO21);
        let mut buf = [PulseCode::end_marker(); 13 * 24];
        let mut previous: Option<pdn_link::ui::Cues> = None;
        let mut $fx = |c: pdn_link::ui::Cues| {
            if previous.is_none_or(|v| v.motor != c.motor) {
                motor.set_duty_hw(c.motor as u32);
            }
            if previous.is_none_or(|v| v.display != c.display) {
                crate::effects::encode(&c.display, &mut buf);
                if display.transmit(&buf).is_err() {
                    previous = None;
                    return;
                }
            }
            if previous.is_none_or(|v| v.grip != c.grip) {
                crate::effects::encode(&c.grip, &mut buf);
                if grip.transmit(&buf[..6 * 24]).is_err() {
                    previous = None;
                    return;
                }
            }
            previous = Some(c);
        };
    };
}
pub(crate) use init;
