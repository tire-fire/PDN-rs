int rebootSuffix = 0;
bool rev = false;
unsigned long benchTime = 10000;
bool blackout = false, dupFrames = false;
int drops = 0;
// Rename only the imported entry point.
// NOLINTNEXTLINE(readability-identifier-naming)
#define main interactive_main
#include "cli/cli-main.cpp"
#undef main
#include <sstream>
using namespace cli;
extern "C" {
void* create(size_t, bool);
void destroy(void*);
void feed(void*, uint32_t, size_t, const uint8_t*, size_t);
void deliver(void*, uint32_t, const uint8_t*, uint8_t, const uint8_t*, size_t);
void tick(void*, uint32_t, bool, bool);
int value(void*, size_t);
uint8_t leader(void*);
bool closed(void*);
void restart(void*);
void upload(void*, bool);
}
std::vector<DeviceInstance> d;
void* rust[32] = {};
bool pressed[32] = {}, online = true;
size_t sent = 0, received = 0;
static_assert(sizeof(MatchPacket) == 60);
static_assert(offsetof(MatchPacket, playerDrawTime) == 43);
bool nativeCli = getenv("CLI_TIMING") != nullptr;
bool raw = getenv("RAW_HOST") != nullptr;
// Broker payload omits the one-byte packet kind. Only
// MatchPacket::playerDrawTime changes width between the 32-bit ESP32-S3 and
// 64-bit Linux.
std::vector<uint8_t> host(const uint8_t* p, size_t n) {
    std::vector<uint8_t> b(p, p + n);
    if (n == 56 && !raw) b.insert(b.begin() + 47, 4, (p[46] & 128) ? 255 : 0);
    return b;
}
std::vector<uint8_t> target(const uint8_t* p, size_t n) {
    std::vector<uint8_t> b(p, p + n);
    if (n == 60 && !raw) {
        for (int i = 47; i < 51; i++)
            if (b[i] != ((b[46] & 128) ? 255 : 0)) abort();
        b.erase(b.begin() + 47, b.begin() + 51);
    }
    return b;
}
extern "C" bool emit(size_t i, const uint8_t* dst, const uint8_t* data, size_t n) {
    if (!n) abort();
    std::vector<uint8_t> b =
    data[0] == 1 ? host(data + 1, n - 1) : std::vector<uint8_t>(data + 1, data + n);
    int rc = d[i].peerCommsDriver->sendData(dst, PktType(data[0]), b.data(), b.size());
    if (!rc) ++sent;
    return rc == 0;
}
extern "C" void hello(size_t i, const uint8_t* data) {
    for (auto p : {d[i].serialOutDriver, d[i].serialInDriver})
        for (int j = 0; j < 19; ++j)
            p->print(char(data[j]));
}
void bindRust(int i) {
    DeviceInstance& v = d[i];
    NativePeerCommsDriver* peer = v.peerCommsDriver;
    if (peer->getMacAddress()[5] != i + 1) abort();
    rust[i] = create(i, v.isHunter);
    peer->enable();
    for (int k = 0; k < static_cast<int>(PktType::kNumPacketTypes); ++k) {
        peer->clearSendStatusHandler(PktType(k));
        peer->setPacketHandler(
        PktType(k),
        [i, k](const uint8_t* src, const uint8_t* b, size_t n, void*) {
            received++;
            if (k == 1) {
                std::vector<uint8_t> v = target(b, n);
                deliver(rust[i], benchTime, src, k, v.data(), v.size());
            } else
                deliver(rust[i], benchTime, src, k, b, n);
        },
        nullptr);
    }
}
#include "audit.hpp"
void advance() {
    NativePeerBroker& broker = NativePeerBroker::getInstance();
    if (rev) broker.reverseBatch();
    broker.deliverPackets();
    faults::beforeSerial(d);
    SerialCableBroker::getInstance().transferData();
    if (!nativeCli && !getenv("KEEP_STALE"))
        for (auto& v : d) {
            v.serialOutDriver->clearOutput();
            v.serialInDriver->clearOutput();
        }
    for (size_t i = 0; i < d.size(); ++i) {
        DeviceInstance& v = d[i];
        int pre = get(i, 1) + get(i, 2);
        if (!rust[i]) {
            if (nativeCli || benchTime % 20 == 0) v.pdn->getRemoteDeviceCoordinator()->emitHello();
            v.pdn->loop();
            collect(i);
        } else {
            int j = 0;
            for (auto p : {v.serialOutDriver, v.serialInDriver}) {
                std::vector<uint8_t> b;
                while (p->available())
                    b.push_back(static_cast<uint8_t>(p->read()));
                if (!b.empty()) feed(rust[i], benchTime, j, b.data(), b.size());
                ++j;
            }
            v.peerCommsDriver->exec();
            tick(rust[i], benchTime, pressed[i], online);
            pressed[i] = false;
        }
        int post = get(i, 1) + get(i, 2);
        if (post != pre) {
            if (post != pre + 1)
                std::cout << "FAIL score jump " << i << " " << pre << " -> " << post << "\n";
            if (get(i, 0) == 19 && get(i, 3) == 0 && d.size() == 2)
                std::cout << "FAIL scored without pending record " << i << "\n";
        }
    }
    benchTime += 5;
}
int main(int argc, char** argv) {
    if (argc != 2) return 2;
    if (std::string(argv[1]) == "layout") {
        MatchPacket draw = {
        "01010101-0101-4101-8101-010101010101", "9001", 1, 123456, 270, MatchCmd::DRAW_RESULT, 255};
        const uint8_t* p = reinterpret_cast<const uint8_t*>(&draw);
        std::vector<uint8_t> b = target(p, sizeof(draw));
        if (host(b.data(), b.size()) != std::vector<uint8_t>(p, p + sizeof(draw))) return 5;
        std::cout.write(reinterpret_cast<const char*>(b.data()), b.size());
        return 0;
    }
    std::string mask = argv[1];
    NativeClockDriver clock("global_clock");
    NativeLoggerDriver log("global_logger");
    log.setSuppressOutput(true);
    g_logger = &log;
    SimpleTimer::setPlatformClock(&clock);
    IdGenerator::initialize(benchTime);
    d.reserve(32);
    auto add = [&](bool h) {
        int i = d.size();
        if (i >= 32) abort();
        d.push_back(DeviceFactory::createDevice(i, h));
        if (mask.at(i) == 'R') bindRust(i);
    };
    add(true);
    CommandProcessor cp;
    Renderer rend;
    int sel = 0;
    auto cmd = [&](const std::string& s) { cp.execute(s, d, sel, rend); };
    auto state = [&](int i) {
        if (rust[i]) return value(rust[i], 0);
        State* s = d[i].getCurrentState();
        return s ? s->getStateId() : -1;
    };
    auto press = [&](int i) {
        if (rust[i])
            pressed[i] = true;
        else
            cmd("b " + std::to_string(i));
    };
    auto wait = [](int ms) {
        for (int m = 0; m < ms; m += 5)
            advance();
    };
    constexpr int STEP = 5;
    bool started = false;
    std::string line;
    while (getline(std::cin, line)) {
        std::istringstream in(line);
        std::string op, a, b;
        int i, x;
        in >> op;
        if (op.empty()) continue;
        if (op == "add") {
            in >> a;
            add(a == "hunter");
            continue;
        }
        if (!started) {
            started = true;
            wait(3000);
        }
        if (faults::command(op, in, d)) continue;
        if (op == "assert" || op == "snapshot" || op == "persist" || op == "synced") {
            check(line);
            continue;
        }
        if (op == "checkpair") {
            in >> i >> x;
            IDs left = pending(i), right = pending(x);
            report(!left.empty() && left == right && outcomes[i] == outcomes[x], line);
            continue;
        }
        if (op == "jump") {
            in >> x;
            benchTime += x;
            wait(100);
            continue;
        }
        if (op == "power" || op == "brownout") {
            std::vector<CableConnection> connections =
            SerialCableBroker::getInstance().getConnections();
            in >> i;
            SerialCableBroker::getInstance().disconnectDevice(i);
            if (rust[i]) {
                restart(rust[i]);
                pressed[i] = false;
            } else {
                NativePrefsDriver prefs = *d[i].storageDriver;
                bool h = d[i].isHunter;
                DeviceFactory::destroyDevice(d[i]);
                rebootSuffix = i + 1;
                d[i] = DeviceFactory::createDevice(i, h);
                rebootSuffix = 0;
                *d[i].storageDriver = prefs;
            }
            if (op == "brownout")
                for (auto& link : connections)
                    if (link.deviceA == i || link.deviceB == i)
                        SerialCableBroker::getInstance().connect(link.deviceA, link.deviceB);
            continue;
        }
        if (op == "cable") {
            cmd(line == "cable 2 3" && !d[2].isHunter ? "cable 3 2" : line);
        } else if (op == "disconnect") {
            in >> i;
            SerialCableBroker::getInstance().disconnectDevice(i);
        } else if (op == "wait") {
            in >> x;
            wait(x);
        } else if (op == "b" || op == "press") {
            in >> i;
            press(i);
            wait(STEP);
        } else if (op == "reboot") {
            in >> i;
            if (rust[i])
                restart(rust[i]);
            else
                cmd(line);
        } else if (op == "advance-to") {
            int lim;
            in >> i >> x >> lim;
            while (lim > 0 && state(i) != x) {
                wait(STEP);
                lim -= STEP;
            }
            if (state(i) != x) std::cout << "TIMEOUT\n";
        } else if (op == "reverse") {
            in >> a;
            rev = a == "on";
        } else if (op == "radio") {
            in >> a;
            blackout = a == "offline";
        } else if (op == "duplicate") {
            in >> a;
            dupFrames = a == "on";
        } else if (op == "drop")
            in >> drops;
        else if (op == "http") {
            in >> a;
            online = a != "offline";
            MockHttpServer::getInstance().setOffline(a == "offline");
        } else if (op == "upload") {
            in >> i;
            if (rust[i])
                upload(rust[i], online);
            else
                d[i].pdn->setActiveApp(StateId(MATCH_APP_ID), StateId(20));
            wait(1000);
        } else if (op == "play" || op == "auto") {
            in >> x;
            int age[32] = {};
            for (int t = 0; t < x; t += STEP) {
                bool done = true;
                for (int k = 0; k < static_cast<int>(d.size()); k++) {
                    int s = state(k);
                    done &= s == 26;
                    if (s == 14 || s == 16) {
                        if (age[k] >= 100 + std::max(STEP * 3, 20) * k &&
                            age[k] < 100 + std::max(STEP * 3, 20) * k + STEP)
                            press(k);
                        age[k] += STEP;
                    } else
                        age[k] = 0;
                }
                if (done && op == "play") break;
                wait(STEP);
            }
        } else if (op == "expect") {
            in >> i >> a >> x;
            DeviceInstance& v = d[i];
            GameContext c = v.gameSession->getContext();
            ShootoutManager* sm = c.shootoutManager;
            MatchManager* m = c.matchManager;
            int val = -1;
            if (getenv("TRACE") && a == "state") {
                RemoteDeviceCoordinator* rdc = c.remoteDeviceCoordinator;
                int head =
                rust[i] ? leader(rust[i]) : (rdc->getHeadMac() ? rdc->getHeadMac()[5] : 0);
                std::cout << "TRACE t=" << benchTime << " node=" << i << " engine=" << mask[i]
                          << " headSuffix=" << head
                          << " ring=" << (rust[i] ? closed(rust[i]) : rdc->isInRing())
                          << " state=" << state(i) << std::endl;
            }
            if (rust[i]) {
                std::vector<std::string> keys = {"state", "wins",  "losses", "queued",
                                                 "links", "boost", "winner", "members"};
                auto k = find(keys.begin(), keys.end(), a);
                if (k == keys.end()) return 3;
                val = value(rust[i], k - keys.begin());
            } else {
                if (a == "state") val = state(i);
                if (a == "wins") val = v.player->getWins();
                if (a == "losses") val = v.player->getLosses();
                if (a == "boost") val = m->getLastMatchDisplay().boostMs;
                if (a == "queued") val = m->getStoredMatchCount();
                if (a == "winner") val = static_cast<int>(sm->getTournamentWinner()[5]) - 1;
                if (a == "links")
                    val = (c.remoteDeviceCoordinator->getJackStatus(
                           SerialIdentifier::OUTPUT_JACK) == JackStatus::CONNECTED) +
                          (c.remoteDeviceCoordinator->getJackStatus(SerialIdentifier::INPUT_JACK) ==
                           JackStatus::CONNECTED);
            }
            std::cout << (val == x ? "PASS " : "FAIL ") << line << " got " << val << std::endl;
        } else if (op != "quit")
            return 4;
    }
    faults::stats();
    std::cout << "wire " << sent << " " << received << std::endl;
    for (size_t i = 0; i < d.size(); i++) {
        if (rust[i]) destroy(rust[i]);
        DeviceFactory::destroyDevice(d[i]);
    }
}
