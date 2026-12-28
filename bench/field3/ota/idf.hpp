#pragma once
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>
#define CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE 1
#define CONFIG_SECURE_SIGNED_ON_UPDATE 1
#define CONFIG_APP_COMPILE_TIME_DATE 1
#define CONFIG_ESP_TASK_WDT_PANIC 1
#define CONFIG_ESP_TASK_WDT_TIMEOUT_S 30

using esp_err_t = int;
using esp_ota_handle_t = unsigned;
using esp_ota_img_states_t = int;
constexpr unsigned ESP_APP_DESC_MAGIC_WORD = 0xabcd5432;
constexpr int ESP_OK = 0, ESP_OTA_IMG_PENDING_VERIFY = 1, SPI_FLASH_SEC_SIZE = 4096;
// The test doubles must expose the ESP-IDF C API names.
// NOLINTBEGIN(readability-identifier-naming)
struct esp_image_header_t {
    char data[24];
};
struct esp_image_segment_header_t {
    char data[8];
};
struct esp_app_desc_t {
    uint32_t magic_word;
    uint8_t pad[76];
    char time[16], date[16], idf[32];
    uint8_t app_elf_sha256[32], tail[80];
};
static_assert(sizeof(esp_app_desc_t) == 256 && offsetof(esp_app_desc_t, app_elf_sha256) == 144);
struct esp_partition_t {
    unsigned address, size;
};
using esp_partition_pos_t = esp_partition_t;
struct esp_image_metadata_t {
    unsigned image_len;
};
esp_partition_t live{0, 8192}, spare{8192, 8192};
esp_app_desc_t current{};
std::vector<uint8_t> bank(8192, 255), trusted;
bool pending = false, switched = false, marked = false, guarded = false, started = false;
unsigned long at = 0, feed_at = 0;
int erases = 0;
std::string fault;
const esp_partition_t* esp_ota_get_running_partition() { return &live; }
const esp_partition_t* esp_ota_get_next_update_partition(void*) { return &spare; }
int esp_ota_get_state_partition(const esp_partition_t*, int* v) {
    *v = pending ? 1 : 2;
    return 0;
}
int esp_task_wdt_add(void*) {
    guarded = true;
    feed_at = at;
    return 0;
}
int esp_task_wdt_reset() {
    feed_at = at;
    return 0;
}
int esp_task_wdt_delete(void*) {
    guarded = false;
    return 0;
}
int esp_ota_begin(const esp_partition_t*, size_t len, esp_ota_handle_t* h) {
    if (pending || len != bank.size()) return -1;
    bank.assign(len, 255);
    erases++;
    *h = 1;
    return 0;
}
int esp_ota_write_with_offset(unsigned handle, const uint8_t* data, size_t n, unsigned off) {
    assert(handle && off + n <= bank.size());
    for (size_t i = 0; i < n; i++)
        bank[off + i] &= data[i];
    return 0;
}
int esp_ota_end(unsigned) { return (bank == trusted && fault != "reject") ? 0 : -1; }
void esp_ota_abort(unsigned) {}
const esp_app_desc_t* esp_app_get_description() { return &current; }
int esp_ota_get_partition_description(const esp_partition_t*, esp_app_desc_t* out) {
    memcpy(out, bank.data() + 32, sizeof(*out));
    return 0;
}
int esp_ota_set_boot_partition(const esp_partition_t*) {
    if (fault == "select") return -1;
    switched = true;
    return 0;
}
int esp_partition_erase_range(const esp_partition_t*, size_t off, size_t n) {
    assert(off + n <= bank.size());
    std::fill_n(bank.begin() + off, n, 255);
    return 0;
}
int esp_image_get_metadata(const esp_partition_pos_t*, esp_image_metadata_t*) { return -1; }
int esp_partition_read(const esp_partition_t*, size_t, uint8_t*, size_t) { return -1; }
int esp_ota_mark_app_valid_cancel_rollback() {
    if (fault == "confirm") return -1;
    marked = true;
    pending = false;
    return 0;
}
void esp_restart() { started = true; }
const char* esp_err_to_name(int) { return "simulated"; }
// NOLINTEND(readability-identifier-naming)
