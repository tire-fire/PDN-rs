// Reuse the native benchmark's clock, logger and I/O fakes.
// Rename only the imported entry point.
// NOLINTNEXTLINE(readability-identifier-naming)
#define main unused_benchmark_main
#include "src/cli/perf-main.cpp"
#undef main
#include "game/quickdraw-apps.hpp"
#include "device/drivers/native/native-button-driver.hpp"
#include "device/drivers/native/native-display-driver.hpp"
#include "device/drivers/native/native-haptics-driver.hpp"
#include "device/drivers/native/native-light-strip-driver.hpp"
#include <iostream>
#include <sstream>
struct Storage : StubStorage {
    std::string payload;
    std::string read(const std::string&, const std::string&, const std::string&) override {
        return payload;
    }
    uint8_t n = 0;
    size_t write(const std::string&, const std::string&, const std::string& s) override {
        payload = s;
        return s.size();
    }
    uint8_t readUChar(const std::string&, const std::string& key, uint8_t) override {
        return key == "test_key" ? 123 : n;
    }
    size_t writeUChar(const std::string&, const std::string& key, uint8_t value) override {
        if (key != "test_key") n = value;
        return 1;
    }
};
struct Jack : RemoteDeviceCoordinator {
    bool up = true;
    JackStatus getJackStatus(SerialIdentifier) override {
        return up ? JackStatus::CONNECTED : JackStatus::DISCONNECTED;
    }
};
struct Radio : StubPeerComms {
    long draw = -1, never = -1;
    int sendData(const uint8_t*, PktType type, const uint8_t* data, size_t length) override {
        if (type == PktType::kMatchCommand && length == sizeof(MatchPacket)) {
            MatchPacket pkt;
            std::memcpy(&pkt, data, length);
            if (pkt.command == MatchCmd::DRAW_RESULT) draw = pkt.playerDrawTime;
            if (pkt.command == MatchCmd::NEVER_PRESSED) never = pkt.playerDrawTime;
        }
        return 1;
    }
};
struct Bench : PDN {
    NativeButtonDriver a{"a", 15}, b{"b", 16};
    NativeDisplayDriver display{"display"};
    NativeLightStripDriver lights{"led"};
    LightManager lm{lights};
    NativeHapticsDriver motor{"haptic", 17};
    Radio peer;
    StubHttpClient http;
    WirelessManager radio{&peer, &http};
    Storage storage;
    Jack jack;
    Display* getDisplay() override { return &display; }
    Button* getPrimaryButton() override { return &a; }
    Button* getSecondaryButton() override { return &b; }
    Haptics* getHaptics() override { return &motor; }
    LightManager* getLightManager() override { return &lm; }
    WirelessManager* getWirelessManager() override { return &radio; }
    RemoteDeviceCoordinator* getRemoteDeviceCoordinator() override { return &jack; }
    StorageInterface* getStorage() override { return &storage; }
};
#ifndef GAME_HELPERS_ONLY
int main() {
    NullLogger logger;
    g_logger = &logger;
    StepClock clock;
    SimpleTimer::setPlatformClock(&clock);
    IdGenerator::initialize(42);
    std::string line;
    while (std::getline(std::cin, line)) {
        std::istringstream input(line);
        std::string name;
        bool hunter;
        input >> name >> hunter;
        clock.set(10000);
        Bench d;
        Player p;
        char id[] = "self";
        p.setUserID(id);
        p.setIsHunter(hunter);
        MatchManager m(&d.radio);
        m.initialize(&p, &d.storage);
        m.setRemoteDeviceCoordinator(&d.jack);
        PosseManager posse(&p, &d.radio, &d.jack);
        GameContext ctx{&p, &m, &d.jack, &posse, nullptr, nullptr, &d.radio};
        uint8_t mac[6] = {2, 2, 2, 2, 2, 2};
        const char* uuid = "12345678-1234-1234-1234-123456789abc";
        m.receiveMatch(uuid, "peer", !hunter, mac);
        MatchApp app(ctx);
        HubApp hub(ctx);
        d.loadAppConfig({{StateId(MATCH_APP_ID), &app}, {StateId(HUB_APP_ID), &hub}},
                        StateId(MATCH_APP_ID));
        int dt, up, taps, cmd, raw, boost, tick = 0;
        while (input >> dt >> up >> taps >> cmd >> raw >> boost) {
            d.peer.draw = d.peer.never = -1;
            clock.advance(dt);
            d.jack.up = up;
            for (int i = 0; i < taps; i++)
                d.a.execCallback(ButtonInteraction::PRESS);
            if (cmd) {
                MatchCommand draw(mac, cmd == 2 ? MatchCmd::NEVER_PRESSED : MatchCmd::DRAW_RESULT,
                                  uuid, "peer", raw, !hunter);
                draw.boostMs = boost;
                m.listenForMatchEvents(draw);
            }
            d.Device::loop();
            int state = d.getActiveApp()->getCurrentState()->getStateId();
            std::cout << name << " " << ++tick << " " << state << " " << p.getWins() << " "
                      << p.getLosses() << " " << static_cast<int>(d.storage.n) << " " << d.peer.draw
                      << " " << d.peer.never << "\n";
            if (state == IDLE || (name.find("cycle") != 0 && (state == WIN || state == LOSE)))
                break;
        }
    }
}
#endif
