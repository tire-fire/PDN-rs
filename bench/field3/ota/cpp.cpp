#include "idf.hpp"

#include "device/drivers/esp32-s3/esp32-s3-firmware-store.hpp"
#include "device/firmware-update-manager.hpp"
LoggerInterface* g_logger = nullptr;
struct Time final : PlatformClock {
    unsigned long milliseconds() override { return at; }
} timerClock;
struct Radio final : PeerCommsInterface {
    PacketCallback cb;
    int sendData(const uint8_t*, PktType, const uint8_t*, size_t) override { return 0; }
    void setPacketHandler(PktType, PacketCallback c, void*) override { cb = c; }
    void clearPacketHandler(PktType) override { cb = nullptr; }
    const uint8_t* getGlobalBroadcastAddress() override { return nullptr; }
    uint8_t* getMacAddress() override { return nullptr; }
    void setPeerCommsState(PeerCommsState) override {}
    PeerCommsState getPeerCommsState() override { return PeerCommsState::ENABLED; }
    void enable() override {}
    void disable() override {}
};
int main(int argc, char** argv) {
    assert(argc == 3);
    std::ifstream f(argv[1], std::ios::binary);
    trusted.assign(std::istreambuf_iterator<char>(f), std::istreambuf_iterator<char>());
    fault = argv[2];
    pending = fault == "pending";
    current.magic_word = ESP_APP_DESC_MAGIC_WORD;
    strcpy(current.date, "Jun 10 2026");
    strcpy(current.time, "09:10:11");
    SimpleTimer::setPlatformClock(&timerClock);
    Radio radio;
    Esp32S3FirmwareStore store("store");
    FirmwareUpdateManager manager(&radio, &store);
    manager.setEligible(true);
    int action;
    while (std::cin >> at >> action) {
        if (action == -1)
            manager.setEligible(false);
        else if (action >= 0) {
            std::vector<uint8_t> wire(action);
            std::cin.get();
            std::cin.read(reinterpret_cast<char*>(wire.data()), action);
            assert(std::cin && wire.at(0) == 16);
            radio.cb(nullptr, wire.data() + 1, wire.size() - 1, nullptr);
        }
        manager.sync();
        if (switched) break;
    }
    assert(switched == started);
    std::cout << switched << " " << erases << " " << (bank[0] == 0xe9);
    if (switched) {
        pending = true;
        at = 0;
        guarded = false;
        Esp32S3FirmwareStore trial("trial");
        trial.exec();
        std::cout << " " << guarded;
        unsigned confirmed = 0;
        for (at = 1; at <= 16000; at++) {
            trial.exec();
            if (marked && !confirmed) confirmed = at;
        }
        std::cout << " " << confirmed;
    } else
        std::cout << " 0 0";
    std::cout << "\n";
}
