#define GAME_HELPERS_ONLY
#include "test/game/native.cpp"
#include "apps/player-fetch/player-fetch-states.hpp"
#include <queue>
#include <cassert>
static const char HTTP_TAG[] = "sim";
struct Server : StubHttpClient {
    std::queue<HttpRequest> httpQueue;
    HttpRequest* currentRequest = nullptr;
    unsigned long retryAt = 0;
    bool queueRequest(HttpRequest&& r) override {
        httpQueue.push(std::move(r));
        return true;
    }
    bool isConnected() override { return true; }
    HttpClientState getHttpClientState() override { return HttpClientState::CONNECTED; }
#include "build/callback.inc"
};
struct Fixture : Bench {
    Server server;
    WirelessManager wm{&peer, &server};
    WirelessManager* getWirelessManager() override { return &wm; }
};
int main(int argc, char** argv) {
    NullLogger logger;
    g_logger = &logger;
    StepClock clock;
    clock.set(10000);
    SimpleTimer::setPlatformClock(&clock);
    IdGenerator::initialize(42);
    Fixture d;
    Server& http = d.server;
    bool get = std::string(argv[1]) == "get";
    PlayerProvider players;
    players.setRegistrationPin("0007");
    MatchManager matches(&d.wm);
    matches.initialize(players.getPlayer(), &d.storage);
    d.storage.payload =
    R"({"match_id":"12345678-aaaa-4aaa-8aaa-000000000000","hunter":"0007","bounty":"7654","winner_is_hunter":false,"hunter_time":145,"bounty_time":0})";
    d.storage.n = 1;
    GameContext ctx{players.getPlayer(), &matches, &d.jack, nullptr, nullptr, nullptr, &d.wm};
    UploadMatchesState put(ctx);
    FetchUserState fetch(&d.wm, &players);
    if (get)
        fetch.onStateMounted(&d);
    else
        put.onStateMounted(&d);
    int n = 0;
    unsigned due = 0;
    int status = 0;
    std::string profile("\x0a\x10", 2);
    profile += std::string(16, 1);
    profile += "\x22\x03"
               "Ada";
    profile += "\x32\x10";
    profile += std::string(16, 2);
    profile += "\x3a\x06"
               "BoUnTy";
    for (unsigned t = 0; t <= 65000; t += 10) {
        clock.set(10000 + t);
        if (!http.httpQueue.empty() && clock.time_ms >= http.retryAt) {
            HttpRequest& req = http.httpQueue.front();
            if (!req.inProgress) {
                assert(req.method == (get ? "GET" : "PUT"));
                assert(req.path == (get ? "/device/players/by-pin/0007" : "/api/matches"));
                if (!get) assert(req.payload == "{\"matches\":[" + d.storage.payload + "]}");
                std::string script(argv[std::min(argc - 1, 2 + n++)]);
                auto sep = script.find(':');
                status = std::stoi(script);
                due = t + std::stoul(script.substr(sep + 1));
                req.inProgress = true;
            }
            if (t >= due) {
                if (status == 0)
                    http.endAttempt({WirelessError::CONNECTION_FAILED, "no response"});
                else if (status >= 200 && status < 300) {
                    req.responseData = status == 299   ? profile.substr(0, 4)
                                       : status == 204 ? ""
                                         : get         ? profile
                                                       : "{}";
                    http.completeFront(true, {});
                } else
                    http.completeFront(false, {status >= 500 ? WirelessError::SERVER_ERROR
                                                             : WirelessError::INVALID_RESPONSE,
                                               "error"});
            }
        }
        if (get)
            fetch.onStateLoop(&d);
        else
            put.onStateLoop(&d);
        bool good = get ? fetch.transitionToWelcome() && players.hasPlayer() : d.storage.n == 0;
        bool rejected = get ? fetch.transitionToPinEntry() : put.transitionToSleep();
        if (good || rejected) {
            std::cout << (good ? "accepted" : "retained") << " " << n << " " << t << std::endl;
            return 0;
        }
    }
    std::cout << "stuck " << n << " 65000\n";
}
