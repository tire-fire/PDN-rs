#pragma once
#include <ArduinoJson.h>
#include <set>
#include <sstream>
using IDs = std::set<std::string>;
IDs snapshots[32], receipts[32];
std::map<std::string, bool> outcomes[32];
std::map<std::string, IDs> owners;
extern "C" void receipt(size_t i, const uint8_t* p) {
    receipts[i].insert(std::string((const char*)p, strnlen((const char*)p, 37)));
}
// Rust FFI symbol.
// NOLINTNEXTLINE(readability-identifier-naming)
extern "C" void queued_id(void*, size_t, uint8_t*);
std::vector<std::string> ids(const std::string& json, int device = -1) {
    JsonDocument doc;
    std::vector<std::string> rows;
    if (deserializeJson(doc, json)) return {"INVALID"};
    for (JsonVariant row : doc["matches"].as<JsonArray>()) {
        rows.emplace_back(row["match_id"] | "");
        if (device >= 0) outcomes[device][rows.back()] = row["winner_is_hunter"].as<bool>();
    }
    return rows;
}
void collect(size_t i) {
    MockHttpServer& server = MockHttpServer::getInstance();
    for (auto& req : server.getHistory())
        if (req.success && req.path == "/api/matches")
            for (auto& id : ids(req.requestBody))
                receipts[i].insert(id);
    server.clearHistory();
}
int get(int i, int k) {
    if (rust[i]) return value(rust[i], k);
    DeviceInstance& v = d[i];
    GameContext c = v.gameSession->getContext();
    switch (k) {
        case 0: return v.getCurrentState() ? v.getCurrentState()->getStateId() : -1;
        case 1: return v.player->getWins();
        case 2: return v.player->getLosses();
        case 3: return c.matchManager->getStoredMatchCount();
        case 6: return static_cast<int>(c.shootoutManager->getTournamentWinner()[5]) - 1;
    }
    return -1;
}
IDs pending(int i) {
    std::vector<std::string> rows;
    if (rust[i]) {
        for (int j = 0; j < get(i, 3); ++j) {
            uint8_t b[73] = {};
            queued_id(rust[i], j, b);
            b[36] = 0;
            rows.emplace_back(reinterpret_cast<char*>(b));
            outcomes[i][rows.back()] = b[45] != 0;
        }
    } else
        rows = ids(d[i].gameSession->getContext().matchManager->toJson(), i);
    IDs result(rows.begin(), rows.end());
    bool ok = result.size() == rows.size() && result.size() == static_cast<size_t>(get(i, 3));
    for (auto& id : result)
        ok &= id.size() == 36 && !receipts[i].count(id);
    std::cout << (ok ? "PASS " : "FAIL ") << "unique " << i << " rows=" << rows.size()
              << " ids=" << result.size() << "\n";
    return result;
}
void report(bool ok, const std::string& line) {
    std::cout << (ok ? "PASS " : "FAIL ") << line << "\n";
}
void check(const std::string& line) {
    std::istringstream in(line);
    std::string op, kind;
    int i;
    in >> op;
    if (op != "assert") {
        in >> i;
        IDs now = pending(i);
        if (op == "snapshot") {
            snapshots[i] = now;
            report(!now.empty(), line);
        }
        if (op == "persist") report(!now.empty() && now == snapshots[i], line);
        if (op == "synced")
            report(!snapshots[i].empty() && now.empty() &&
                   std::includes(receipts[i].begin(), receipts[i].end(), snapshots[i].begin(),
                                 snapshots[i].end()),
                   line + " received=" + std::to_string(receipts[i].size()));
        return;
    }
    in >> kind;
    std::vector<int> g;
    while (in >> i) {
        g.push_back(i);
        if (in.peek() == ',') in.get();
    }
    if (g.empty()) abort();
    bool ok = true;
    std::ostringstream msg;
    msg << line;
    if (kind == "duel") {
        int a = g.at(0), b = g.at(1);
        IDs x = pending(a), y = pending(b);
        ok = x == y && x.size() == 1 && get(a, 1) + get(b, 1) == 1 && get(a, 2) + get(b, 2) == 1 &&
             get(a, 1) == get(b, 2) && get(b, 1) == get(a, 2);
        for (auto& id : x) {
            msg << " id=" << id << " hunter_won=" << outcomes[a][id] << "," << outcomes[b][id];
            ok &= outcomes[a][id] == outcomes[b][id] &&
                  outcomes[a][id] == static_cast<bool>(get(d[a].isHunter ? a : b, 1));
            owners[id].insert(std::to_string(a) + "," + std::to_string(b));
            ok &= owners[id].size() == 1;
        }
    } else if (kind == "ring") {
        int w = get(g.front(), 6);
        ok = std::find(g.begin(), g.end(), w) != g.end();
        int wins = 0, losses = 0;
        for (int a : g) {
            ok &= get(a, 0) == 26 && get(a, 6) == w && get(a, 3) == 0 && get(a, 2) == (a != w);
            wins += get(a, 1);
            losses += get(a, 2);
        }
        ok &= wins == static_cast<int>(g.size() - 1) && losses == wins;
    } else if (kind == "idle" || kind == "clean") {
        for (int a : g)
            ok &=
            kind == "idle" ? get(a, 0) == 8 : get(a, 1) == 0 && get(a, 2) == 0 && get(a, 3) == 0;
    } else
        abort();
    for (int a : g)
        msg << " [" << a << " s" << get(a, 0) << " w" << get(a, 1) << " l" << get(a, 2) << " q"
            << get(a, 3) << " winner" << get(a, 6) << "]";
    report(ok, msg.str());
}
