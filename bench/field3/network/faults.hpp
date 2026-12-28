#pragma once
#include "cli/cli-serial-broker.hpp"
#include "device/drivers/native/native-peer-broker.hpp"
#include <iostream>
#include <random>
#include <set>
#include <sstream>
#include <stdexcept>

// One fresh process per script. No pointers to devices in the delay queue.
// Only the native harness includes this file. Time is on its 5 ms clock.
extern unsigned long benchTime;
namespace faults {
struct Profile {
    unsigned seed = 0, loss = 0, latency = 0, jitter = 0, capacity = 0, copies = 0, refusal = 0;
};
inline Profile profile;
struct Counters {
    unsigned sent = 0, refused = 0, recipients = 0, lost = 0, delayed = 0, congestion = 0,
             duplicate = 0, cuts = 0, mutedBytes = 0;
};
inline Counters count;
using Edge = std::pair<int, int>;
inline std::map<Edge, unsigned> lossByLink;
inline std::map<Edge, std::mt19937> generators;
inline std::multimap<unsigned long, PeerPacket> waiting;
inline std::set<int> muted;

// Each direction has its own stream. A changed number of transmissions on
// one direction cannot shift the schedule on unrelated links.
inline std::mt19937& randomFor(int src, int dst) {
    return generators
    .try_emplace({src, dst}, profile.seed ^ ((src + 1) * 65537u) ^ ((dst + 1) * 104729u))
    .first->second;
}
inline bool refuse(const uint8_t* src) {
    ++count.sent;
    return profile.refusal && randomFor(src[5] - 1, -1)() % 100 < profile.refusal;
}
inline void recipient(const PeerPacket& frame, const std::array<uint8_t, 6>& dst) {
    ++count.recipients;
    int a = frame.srcMac[5] - 1, b = dst[5] - 1;
    std::mt19937& gen = randomFor(a, b);
    auto it = lossByLink.find({a, b});
    unsigned loss = it == lossByLink.end() ? profile.loss : it->second;
    if (gen() % 100 < loss) {
        ++count.lost;  // accepted at send; no driver failure reported
        return;
    }
    int copies = (gen() % 100 < profile.copies) ? 2 : 1;
    for (int n = 0; n < copies; ++n) {
        if (profile.capacity && waiting.size() >= profile.capacity) {
            ++count.congestion;
            continue;
        }
        std::mt19937::result_type delay = profile.latency + gen() % (profile.jitter + 1);
        if (delay) ++count.delayed;
        if (n) ++count.duplicate;
        PeerPacket& item = waiting.emplace(benchTime + delay, frame)->second;
        item.dstMac = dst;
        item.isBroadcast = false;
    }
}
template <typename Peers>
inline void route(const std::vector<PeerPacket>& batch, const Peers& peers) {
    for (const auto& p : batch) {
        if (p.isBroadcast) {
            for (const auto& entry : peers)
                if (entry.first != p.srcMac) recipient(p, entry.first);
        } else if (peers.count(p.dstMac))
            recipient(p, p.dstMac);
    }
    while (!waiting.empty() && waiting.begin()->first <= benchTime) {
        auto& packet = waiting.begin()->second;
        auto it = peers.find(packet.dstMac);
        if (it != peers.end())
            it->second->receivePacket(packet.srcMac.data(), packet.packetType, packet.data.data(),
                                      packet.data.size());
        waiting.erase(waiting.begin());
    }
}
template <typename Devices> inline void beforeSerial(Devices& d) {
    for (int idx : muted) {
        NativeSerialDriver* jack = d.at(idx).serialOutDriver;
        count.mutedBytes += jack->getOutputBufferSize();
        jack->clearOutput();
    }
}
template <typename Devices>
inline bool command(const std::string& op, std::istream& in, Devices& d) {
    if (op == "rf") {
        Profile p;
        if (!(in >> p.seed >> p.loss >> p.latency >> p.jitter >> p.capacity >> p.copies >>
              p.refusal) ||
            p.loss > 100 || p.refusal > 100 || p.copies > 100 || p.jitter > 60000 ||
            p.latency > 60000)
            throw std::runtime_error("bad rf profile");  // catastrophic: invalid scenario input
        profile = p;
        lossByLink.clear();
        generators.clear();
    } else if (op == "edge") {
        int a, b;
        unsigned rate;
        if (!(in >> a >> b >> rate) || rate > 100 || a == b ||
            static_cast<unsigned>(a) >= d.size() || static_cast<unsigned>(b) >= d.size())
            throw std::runtime_error("bad wireless edge");  // catastrophic: invalid scenario input
        lossByLink[{a, b}] = rate;
    } else if (op == "mute") {
        int idx;
        std::string state;
        if (!(in >> idx >> state) || static_cast<unsigned>(idx) >= d.size() ||
            (state != "on" && state != "off"))
            throw std::runtime_error("bad mute");  // catastrophic: invalid scenario input
        if (state == "on")
            muted.insert(idx);
        else
            muted.erase(idx);
    } else if (op == "cut") {
        int idx;
        if (!(in >> idx))
            throw std::runtime_error("missing jack index");  // catastrophic: invalid scenario input
        cli::SerialCableBroker& cable = cli::SerialCableBroker::getInstance();
        for (auto c : cable.getConnections()) {
            if ((c.deviceA == idx && c.jackA == cli::JackType::OUTPUT_JACK) ||
                (c.deviceB == idx && c.jackB == cli::JackType::OUTPUT_JACK)) {
                if (!cable.disconnect(c.deviceA, c.deviceB)) break;
                ++count.cuts;
                return true;
            }
        }
        throw std::runtime_error("no cable on output jack");  // catastrophic: bad input
    } else
        return false;
    return true;
}
inline void stats() {
    std::cout << "faults sent=" << count.sent << " refused=" << count.refused
              << " recipients=" << count.recipients << " lost=" << count.lost
              << " delayed=" << count.delayed << " congestion=" << count.congestion
              << " duplicate=" << count.duplicate << " cuts=" << count.cuts
              << " muted_bytes=" << count.mutedBytes << " pending=" << waiting.size() << '\n';
}
}  // namespace faults
