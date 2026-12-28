#pragma once

#include <vector>
#include <queue>
#include <map>
#include <array>
#include <cstring>
#include <functional>
#include <mutex>
#include "device/drivers/peer-comms-types.hpp"

// Forward declaration
class NativePeerCommsDriver;

// Packet structure for queued messages
struct PeerPacket {
    std::array<uint8_t, 6> srcMac;
    std::array<uint8_t, 6> dstMac;
    PktType packetType;
    std::vector<uint8_t> data;
    bool isBroadcast;
};

/**
 * Singleton broker that routes packets between NativePeerCommsDriver instances.
 * Simulates ESP-NOW communication for native builds.
 */
class NativePeerBroker {
public:
    /** Reverse queued packets for the reorder scenario. */
    void reverseBatch() {
        std::vector<PeerPacket> v;
        while (!pendingPackets.empty()) {
            v.push_back(pendingPackets.front());
            pendingPackets.pop();
        }
        if (v.size() > 1) std::cout << "REVERSED " << v.size() << "\n";
        for (std::vector<PeerPacket>::reverse_iterator it = v.rbegin(); it != v.rend(); ++it)
            pendingPackets.push(*it);
    }
    /** Return the process-wide simulated radio broker. */
    static NativePeerBroker& getInstance() {
        static NativePeerBroker instance;
        return instance;
    }

    // Prevent copying
    /** Prevent copies of the shared broker. */
    NativePeerBroker(const NativePeerBroker&) = delete;
    /** Prevent replacing the shared broker. */
    NativePeerBroker& operator=(const NativePeerBroker&) = delete;

    /**
     * Register a peer comms driver with its MAC address.
     * Called when a NativePeerCommsDriver is initialized.
     */
    void registerPeer(NativePeerCommsDriver* peer, const uint8_t* macAddress) {
        std::lock_guard<std::mutex> lock(mutex);
        std::array<uint8_t, 6> mac;
        std::memcpy(mac.data(), macAddress, 6);
        peers[mac] = peer;
    }

    /**
     * Unregister a peer comms driver.
     * Called when a NativePeerCommsDriver is destroyed.
     */
    void unregisterPeer(const uint8_t* macAddress) {
        std::lock_guard<std::mutex> lock(mutex);
        std::array<uint8_t, 6> mac;
        std::memcpy(mac.data(), macAddress, 6);
        peers.erase(mac);
    }

    /**
     * Queue a packet for delivery.
     * If dstMac is the broadcast address, packet is delivered to all peers except sender.
     */
    void sendPacket(const uint8_t* srcMac, const uint8_t* dstMac, PktType packetType,
                    const uint8_t* data, size_t length) {
        std::lock_guard<std::mutex> lock(mutex);

        PeerPacket packet;
        std::memcpy(packet.srcMac.data(), srcMac, 6);
        std::memcpy(packet.dstMac.data(), dstMac, 6);
        packet.packetType = packetType;
        packet.data.assign(data, data + length);
        packet.isBroadcast = isBroadcastAddress(dstMac);

        pendingPackets.push(packet);
    }

    /**
     * Deliver pending packets to registered peers.
     * Should be called from the main loop to process queued messages.
     */
    void deliverPackets();

    /**
     * Get the global broadcast address.
     */
    const uint8_t* getBroadcastAddress() const { return broadcastAddress; }

    /**
     * Generate a unique MAC address for a new device.
     */
    void generateUniqueMac(uint8_t* macOut) {
        std::lock_guard<std::mutex> lock(mutex);
        // Generate locally administered unicast MAC
        macOut[0] = 0x02;  // Locally administered bit set
        macOut[1] = 0x00;
        macOut[2] = 0x00;
        macOut[3] = 0x00;
        macOut[4] = (nextMacId >> 8) & 0xFF;
        macOut[5] = nextMacId & 0xFF;
        nextMacId++;
    }

    /**
     * Get count of registered peers.
     */
    size_t getPeerCount() const { return peers.size(); }

    /**
     * Get count of pending packets waiting to be delivered.
     */
    size_t getPendingPacketCount() const { return pendingPackets.size(); }

    /**
     * Check if a MAC address is registered.
     */
    bool isPeerRegistered(const uint8_t* macAddress) const {
        std::array<uint8_t, 6> mac;
        std::memcpy(mac.data(), macAddress, 6);
        return peers.find(mac) != peers.end();
    }

private:
    NativePeerBroker()
        : nextMacId(1) {
        // Initialize broadcast address (all 0xFF)
        std::memset(broadcastAddress, 0xFF, 6);
    }

    bool isBroadcastAddress(const uint8_t* mac) const {
        for (int i = 0; i < 6; i++) {
            if (mac[i] != 0xFF) return false;
        }
        return true;
    }

    bool macEquals(const std::array<uint8_t, 6>& a, const uint8_t* b) const {
        return std::memcmp(a.data(), b, 6) == 0;
    }

    std::map<std::array<uint8_t, 6>, NativePeerCommsDriver*> peers;
    std::queue<PeerPacket> pendingPackets;
    uint8_t broadcastAddress[6];
    uint16_t nextMacId;
    std::mutex mutex;
};
