// Link production MatchManager. Reuse only the native perf fixture's clock, logger and I/O stubs.
// Rename only the imported entry point.
// NOLINTNEXTLINE(readability-identifier-naming)
#define main unused_perf_main
#include "src/cli/perf-main.cpp"
#undef main
#include "device/drivers/native/native-prefs-driver.hpp"
#include <iostream>
#include <stdexcept>

struct Cut {};
struct Media : NativePrefsDriver {
    std::string fault;
    Media()
        : NativePrefsDriver("NVS", {"matches"}) {}
    size_t write(const std::string& ns, const std::string& key, const std::string& value) override {
        if (fault == "before") throw Cut{};  // catastrophic: simulate abrupt power loss
        if (fault == "payload-io") return 0;
        size_t n = NativePrefsDriver::write(ns, key, value);
        if (fault == "prepared") throw Cut{};  // catastrophic: simulate abrupt power loss
        return n;
    }
    size_t writeUChar(const std::string& ns, const std::string& key, uint8_t value) override {
        if (key == "count" && fault == "commit-io") return 0;
        size_t n = NativePrefsDriver::writeUChar(ns, key, value);
        if (key == "count" && fault == "published")
            throw Cut{};  // catastrophic: simulate abrupt power loss
        return n;
    }
    bool clear(const std::string& ns) override {
        if (fault == "before" || fault == "prepared")
            throw Cut{};  // catastrophic: simulate abrupt power loss
        if (fault == "clear-io") return false;
        bool ok = NativePrefsDriver::clear(ns);
        if (fault == "published") throw Cut{};  // catastrophic: simulate abrupt power loss
        return ok;
    }
};

struct Boot {
    StubPeerComms peer;
    StubHttpClient http;
    WirelessManager radio{&peer, &http};
    Player player;
    MatchManager manager{&radio};
    explicit Boot(Media& m) {
        char name[] = "1000";
        player.setUserID(name);
        player.setIsHunter(true);
        manager.initialize(&player, &m);
    }
    bool save(int id) {
        char uuid[37];
        std::snprintf(uuid, sizeof(uuid), "aaaaaaaa-aaaa-4aaa-8aaa-%012d", id);
        uint8_t other[6] = {2, 2, 2, 2, 2, 2};
        manager.receiveMatch(uuid, "2000", false, other);
        manager.setHunterDrawTime(100 + id);
        manager.setBountyDrawTime(500 + id);
        manager.setReceivedDrawResult();
        return manager.finalizeMatch();
    }
    void dump() { std::cout << manager.toJson() << "\n"; }
};
int main(int argc, char** argv) {
    if (argc != 5) return 2;
    NullLogger logger;
    g_logger = &logger;
    StepClock clock;
    SimpleTimer::setPlatformClock(&clock);
    clock.set(10000);
    IdGenerator::initialize(42);
    int n = std::stoi(argv[1]);
    Media media;
    std::string outcome = "cut";
    try {  // catastrophic: simulate abrupt power loss
        Boot b(media);
        for (int i = 1; i <= n; ++i)
            if (!b.save(i)) return 3;
        media.fault = argv[3];
        if (std::string(argv[2]) == "append")
            outcome = b.save(n + 1) ? "ok" : "error";
        else {
            b.manager.clearStorage();
            outcome = "void";
        }
    } catch (Cut&) {  // catastrophic: simulate abrupt power loss
    }
    std::cout << outcome << "\n";
    media.fault = "";
    {
        Boot b(media);
        b.dump();
        if (std::string(argv[4]) == "replay") b.save(n + 1);
        if (b.manager.getStoredMatchCount() == 255) b.manager.clearStorage();
        if (!b.save(999)) return 4;
    }
    Boot next(media);
    next.dump();
}
