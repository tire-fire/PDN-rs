#pragma once

#include "device/drivers/driver-interface.hpp"
#include <chrono>

class NativeClockDriver : public PlatformClockDriverInterface {
public:
    /** Bind the driver name to the simulated clock. */
    explicit NativeClockDriver(const std::string& name)
        : PlatformClockDriverInterface(name) {}

    /** Release the simulated clock. */
    ~NativeClockDriver() override = default;

    /** Report that the test clock is ready. */
    int initialize() override { return 0; }

    /** Leave time advancement to the scenario. */
    void exec() override {
        // No periodic execution needed for clock driver
    }

    /** Read the simulated time in milliseconds. */
    unsigned long milliseconds() override { return benchTime; }

    /** Returns UTC milliseconds from std::chrono::system_clock (plus any synchronized offset). */
    int64_t unixMilliseconds() override {
        const int64_t sysMs = std::chrono::duration_cast<std::chrono::milliseconds>(
                              std::chrono::system_clock::now().time_since_epoch())
                              .count();
        return sysMs + unixOffsetMs;
    }

    /** Sets the UTC wall clock in milliseconds since the Unix epoch without altering
     * milliseconds(). */
    void setUnixMilliseconds(int64_t unixMs) override {
        const int64_t sysMs = std::chrono::duration_cast<std::chrono::milliseconds>(
                              std::chrono::system_clock::now().time_since_epoch())
                              .count();
        unixOffsetMs = unixMs - sysMs;
    }

private:
    int64_t unixOffsetMs = 0;
};
