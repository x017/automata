/* A stand-in for Valve's steam_api library, for tests: the flat API
 * functions automata.steam calls, with no Steam behind them.
 *
 *   cc -shared -fPIC -o libsteam_api.so fake_steam_api.c [-DOLD_SDK]
 *
 * Environment:
 *   FAKE_STEAM_LOG           file every call is appended to, one per line
 *   FAKE_STEAM_FAIL          make SteamAPI_InitFlat fail with this message
 *   FAKE_STEAM_ACHIEVEMENTS  the game's achievements: "ACH_A,ACH_B"
 *   FAKE_STEAM_STATS         its stats: "kills:i,distance:f"
 *   FAKE_STEAM_RESTART       SteamAPI_RestartAppIfNecessary returns true
 *
 * -DOLD_SDK builds an older library: no SteamAPI_InitFlat (SteamAPI_Init
 * instead), and stats arrive only after RequestCurrentStats, as a
 * UserStatsReceived_t callback on the next frame.
 *
 * FakeSteam_SetOverlay(open) queues a GameOverlayActivated_t, as the
 * player pressing Shift+Tab would; opening a dialog does too.
 *
 * Multiplayer (ROADMAP F1h), only with FAKE_STEAM_DIR set:
 *   FAKE_STEAM_DIR     a folder the processes playing together share: one
 *                      file per online user (its UDP port and name), one
 *                      per lobby (its data) and its members
 *   FAKE_STEAM_ID      this user's Steam ID (76561197960287930)
 *   FAKE_STEAM_NAME    this user's name ("Fake Player")
 *   FAKE_STEAM_INVITE  accept an invite to the first lobby someone else
 *                      owns, as soon as there is one (GameLobbyJoinRequested_t)
 *
 * Lobbies answer through call results (SteamAPICallCompleted_t, then
 * SteamAPI_ManualDispatch_GetAPICallResult), as Steam's do. Networking
 * messages go over UDP on 127.0.0.1; a first message from someone this
 * user hasn't sent to waits for AcceptSessionWithUser
 * (SteamNetworkingMessagesSessionRequest_t), and sending to a user who
 * isn't online ends in SteamNetworkingMessagesSessionFailed_t. */

#include <arpa/inet.h>
#include <dirent.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#ifdef _WIN32
#define API __declspec(dllexport)
#pragma pack(push, 8)
#else
#define API __attribute__((visibility("default")))
#pragma pack(push, 4)
#endif
typedef struct {
    int32_t user;
    int32_t callback;
    uint8_t *param;
    int32_t size;
} CallbackMsg;
typedef struct {
    uint8_t active;
    bool user_initiated;
    uint32_t app_id;
    uint32_t pid;
} OverlayActivated;
typedef struct {
    uint64_t game_id;
    int32_t result;
    uint64_t user;
} StatsReceived;
typedef struct {
    uint64_t call;
    int32_t callback;
    uint32_t size;
} CallCompleted;
typedef struct {
    int32_t result;
    uint64_t lobby;
} LobbyCreated;
typedef struct {
    uint32_t count;
} LobbyMatchList;
typedef struct {
    uint64_t lobby;
    uint32_t permissions;
    bool locked;
    uint32_t response;
} LobbyEnter;
typedef struct {
    uint64_t lobby;
    uint64_t friend_;
} LobbyJoinRequested;
#pragma pack(pop)

/* steamnetworkingtypes.h's structures (natural alignment). */
typedef struct {
    int32_t type;
    int32_t size;
    uint64_t steam_id;
    uint8_t rest[120];
} Identity;
typedef struct NetMessage {
    void *data;
    int size;
    uint32_t conn;
    Identity peer;
    int64_t conn_user_data;
    int64_t time_received;
    int64_t number;
    void (*free_data)(struct NetMessage *);
    void (*release)(struct NetMessage *);
    int channel;
    int flags;
    int64_t user_data;
    uint16_t lane;
    uint16_t pad;
} NetMessage;

#define MAX 32
static char ach_names[MAX][64];
static bool ach_done[MAX];
static int n_ach;
static char stat_names[MAX][64];
static char stat_kind[MAX];
static double stat_value[MAX];
static int n_stats;
static bool loaded, running, stats_ready = true, stats_queued;
static int stores;
static uint32_t app_id;

#define QLEN 64
#define QSIZE 512
static uint8_t queue[QLEN][QSIZE];
static int queue_kind[QLEN], queue_size[QLEN], q_head, q_tail;
static uint8_t current[QSIZE];

static int self_token = 1;  /* every interface is this address */

static void logf_(const char *fmt, const char *a, double b) {
    const char *path = getenv("FAKE_STEAM_LOG");
    if (!path) return;
    FILE *f = fopen(path, "a");
    if (!f) return;
    fprintf(f, fmt, a ? a : "", b);
    fputc('\n', f);
    fclose(f);
}

static void push(int kind, const void *data, int size) {
    if ((q_tail + 1) % QLEN == q_head || size > QSIZE) return;
    memcpy(queue[q_tail], data, size);
    queue_kind[q_tail] = kind;
    queue_size[q_tail] = size;
    q_tail = (q_tail + 1) % QLEN;
}

/* --- multiplayer ------------------------------------------------------ */

API void FakeSteam_SetOverlay(int open);

static const char *dir_;          /* FAKE_STEAM_DIR, or NULL: no multiplayer */
static uint64_t my_id = 76561197960287930ULL;
static int sock = -1;
static int lobbies_made;

/* Asynchronous calls: their answers wait for the next frame. */
#define CALLS 32
static struct {
    uint64_t handle;
    int kind, size;
    bool ready;
    uint8_t data[64];
} calls[CALLS];
static uint64_t next_call = 1000;

static uint64_t call_result(int kind, const void *data, int size) {
    for (int i = 0; i < CALLS; i++) {
        if (calls[i].handle == 0) {
            calls[i].handle = next_call++;
            calls[i].kind = kind;
            calls[i].size = size;
            calls[i].ready = false;
            memcpy(calls[i].data, data, size);
            return calls[i].handle;
        }
    }
    return 0;
}

static void path_of(char *out, size_t n, const char *kind, uint64_t id) {
    snprintf(out, n, "%s/%s_%llu", dir_, kind, (unsigned long long)id);
}

/* Users this one talks to: sent to or accepted (their messages come in),
 * asked about (their first message waits), failed (told once). */
#define PEERS 64
static struct {
    uint64_t id;
    bool accepted, asked, failed;
} peers[PEERS];

static int peer(uint64_t id) {
    for (int i = 0; i < PEERS; i++)
        if (peers[i].id == id) return i;
    for (int i = 0; i < PEERS; i++)
        if (peers[i].id == 0) {
            peers[i].id = id;
            peers[i].accepted = peers[i].asked = peers[i].failed = false;
            return i;
        }
    return 0;
}

/* Messages that arrived and wait for Receive (or for their sender to be
 * accepted). */
#define HELD 512
static struct {
    uint64_t from;
    int size;
    uint8_t *data;
} held[HELD];
static int n_held;

static void start_multiplayer(void) {
    dir_ = getenv("FAKE_STEAM_DIR");
    const char *id = getenv("FAKE_STEAM_ID");
    if (id) my_id = strtoull(id, NULL, 10);
    if (!dir_) return;
    sock = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(0x7f000001);
    a.sin_port = 0;
    bind(sock, (struct sockaddr *)&a, sizeof a);
    socklen_t len = sizeof a;
    getsockname(sock, (struct sockaddr *)&a, &len);
    fcntl(sock, F_SETFL, fcntl(sock, F_GETFL, 0) | O_NONBLOCK);
    char path[512];
    path_of(path, sizeof path, "user", my_id);
    FILE *f = fopen(path, "w");
    if (f) {
        const char *name = getenv("FAKE_STEAM_NAME");
        fprintf(f, "%d\n%s\n", ntohs(a.sin_port), name ? name : "Fake Player");
        fclose(f);
    }
}

static int user_port(uint64_t id, char *name, size_t n) {
    char path[512];
    path_of(path, sizeof path, "user", id);
    FILE *f = fopen(path, "r");
    if (!f) return 0;
    int port = 0;
    char line[128] = "";
    if (fscanf(f, "%d\n", &port) != 1) port = 0;
    if (fgets(line, sizeof line, f)) line[strcspn(line, "\n")] = 0;
    fclose(f);
    if (name) snprintf(name, n, "%s", line);
    return port;
}

/* A lobby's data file: "key=value" lines; _owner, _max and _type are the
 * fake's own. */
#define KEYS 32
typedef struct {
    int n;
    char key[KEYS][64];
    char value[KEYS][256];
} Data;

static bool read_data(uint64_t lobby, Data *d) {
    char path[512];
    path_of(path, sizeof path, "lobby", lobby);
    d->n = 0;
    FILE *f = fopen(path, "r");
    if (!f) return false;
    char line[400];
    while (d->n < KEYS && fgets(line, sizeof line, f)) {
        line[strcspn(line, "\n")] = 0;
        char *eq = strchr(line, '=');
        if (!eq) continue;
        *eq = 0;
        snprintf(d->key[d->n], 64, "%.63s", line);
        snprintf(d->value[d->n], 256, "%.255s", eq + 1);
        d->n++;
    }
    fclose(f);
    return true;
}

static void write_data(uint64_t lobby, const Data *d) {
    char path[512], tmp[520];
    path_of(path, sizeof path, "lobby", lobby);
    snprintf(tmp, sizeof tmp, "%s.tmp", path);
    FILE *f = fopen(tmp, "w");
    if (!f) return;
    for (int i = 0; i < d->n; i++) fprintf(f, "%s=%s\n", d->key[i], d->value[i]);
    fclose(f);
    rename(tmp, path);
}

static const char *get(const Data *d, const char *key) {
    for (int i = 0; i < d->n; i++)
        if (strcmp(d->key[i], key) == 0) return d->value[i];
    return "";
}

static void set(Data *d, const char *key, const char *value) {
    for (int i = 0; i < d->n; i++)
        if (strcmp(d->key[i], key) == 0) {
            snprintf(d->value[i], 256, "%s", value);
            return;
        }
    if (d->n < KEYS) {
        snprintf(d->key[d->n], 64, "%s", key);
        snprintf(d->value[d->n], 256, "%s", value);
        d->n++;
    }
}

static int read_members(uint64_t lobby, uint64_t *out, int max) {
    char path[512];
    path_of(path, sizeof path, "members", lobby);
    FILE *f = fopen(path, "r");
    if (!f) return 0;
    int n = 0;
    unsigned long long id;
    while (n < max && fscanf(f, "%llu\n", &id) == 1) out[n++] = id;
    fclose(f);
    return n;
}

static void write_members(uint64_t lobby, const uint64_t *ids, int n) {
    char path[512], tmp[520];
    path_of(path, sizeof path, "members", lobby);
    snprintf(tmp, sizeof tmp, "%s.tmp", path);
    FILE *f = fopen(tmp, "w");
    if (!f) return;
    for (int i = 0; i < n; i++) fprintf(f, "%llu\n", (unsigned long long)ids[i]);
    fclose(f);
    rename(tmp, path);
}

static uint64_t my_lobbies[16];

static void remember_lobby(uint64_t lobby, bool in) {
    for (int i = 0; i < 16; i++) {
        if (in && my_lobbies[i] == 0) {
            my_lobbies[i] = lobby;
            return;
        }
        if (!in && my_lobbies[i] == lobby) my_lobbies[i] = 0;
    }
}

static void leave(uint64_t lobby) {
    uint64_t ids[256];
    int n = read_members(lobby, ids, 256), m = 0;
    for (int i = 0; i < n; i++)
        if (ids[i] != my_id) ids[m++] = ids[i];
    char path[512];
    if (m == 0) {
        path_of(path, sizeof path, "lobby", lobby);
        unlink(path);
        path_of(path, sizeof path, "members", lobby);
        unlink(path);
    } else {
        write_members(lobby, ids, m);
        Data d;
        if (read_data(lobby, &d) && strtoull(get(&d, "_owner"), NULL, 10) == my_id) {
            char owner[32];
            snprintf(owner, sizeof owner, "%llu", (unsigned long long)ids[0]);
            set(&d, "_owner", owner);  /* Steam hands the lobby on */
            write_data(lobby, &d);
        }
    }
    remember_lobby(lobby, false);
}

static bool invited;

static void look_for_invite(void) {
    if (invited || !dir_ || !getenv("FAKE_STEAM_INVITE")) return;
    DIR *d = opendir(dir_);
    if (!d) return;
    struct dirent *e;
    while ((e = readdir(d))) {
        unsigned long long lobby;
        if (sscanf(e->d_name, "lobby_%llu", &lobby) != 1 || strchr(e->d_name, '.')) continue;
        Data data;
        uint64_t owner;
        if (!read_data(lobby, &data)) continue;
        owner = strtoull(get(&data, "_owner"), NULL, 10);
        if (owner == my_id || owner == 0) continue;
        LobbyJoinRequested r = {lobby, owner};
        push(333, &r, sizeof r);
        invited = true;
        logf_("GameLobbyJoinRequested %s%.0f", "", 1);
        break;
    }
    closedir(d);
}

static void receive_udp(void) {
    if (sock < 0) return;
    uint8_t buf[2048];
    for (;;) {
        ssize_t n = recv(sock, buf, sizeof buf, 0);
        if (n < 8) break;
        uint64_t from;
        memcpy(&from, buf, 8);
        int p = peer(from);
        if (!peers[p].accepted && !peers[p].asked) {
            uint8_t req[136];
            Identity ident;
            memset(&ident, 0, sizeof ident);
            ident.type = 16;
            ident.size = 8;
            ident.steam_id = from;
            memcpy(req, &ident, sizeof ident);
            push(1251, req, sizeof req);
            peers[p].asked = true;
        }
        if (n_held >= HELD) continue;
        held[n_held].from = from;
        held[n_held].size = (int)(n - 8);
        held[n_held].data = malloc(n - 8 + 1);
        memcpy(held[n_held].data, buf + 8, n - 8);
        n_held++;
    }
}

static void load(void) {
    if (loaded) return;
    loaded = true;
    char buf[512];
    const char *a = getenv("FAKE_STEAM_ACHIEVEMENTS");
    if (a) {
        strncpy(buf, a, sizeof buf - 1);
        buf[sizeof buf - 1] = 0;
        for (char *t = strtok(buf, ","); t && n_ach < MAX; t = strtok(NULL, ","))
            strncpy(ach_names[n_ach++], t, 63);
    }
    const char *s = getenv("FAKE_STEAM_STATS");
    if (s) {
        strncpy(buf, s, sizeof buf - 1);
        buf[sizeof buf - 1] = 0;
        for (char *t = strtok(buf, ","); t && n_stats < MAX; t = strtok(NULL, ",")) {
            char *colon = strchr(t, ':');
            stat_kind[n_stats] = colon ? colon[1] : 'i';
            if (colon) *colon = 0;
            strncpy(stat_names[n_stats++], t, 63);
        }
    }
    const char *id = getenv("SteamAppId");
    app_id = id ? (uint32_t)atoi(id) : 0;
    start_multiplayer();
}

static int find(char names[][64], int n, const char *name) {
    for (int i = 0; i < n; i++)
        if (strcmp(names[i], name) == 0) return i;
    return -1;
}

#ifndef OLD_SDK
API int SteamAPI_InitFlat(char *err) {
    load();
    const char *fail = getenv("FAKE_STEAM_FAIL");
    logf_("InitFlat app=%s", getenv("SteamAppId"), 0);
    if (fail) {
        if (err) snprintf(err, 1024, "%s", fail);
        return 2;
    }
    running = true;
    return 0;
}
#else
API bool SteamAPI_Init(void) {
    load();
    logf_("Init app=%s", getenv("SteamAppId"), 0);
    if (getenv("FAKE_STEAM_FAIL")) return false;
    running = true;
    stats_ready = false;
    return true;
}
API bool SteamAPI_ISteamUserStats_RequestCurrentStats(void *self) {
    (void)self;
    logf_("RequestCurrentStats", NULL, 0);
    stats_queued = true;
    return true;
}
#endif

API void SteamAPI_Shutdown(void) {
    logf_("Shutdown", NULL, 0);
    running = false;
    if (dir_) {
        for (int i = 0; i < 16; i++)
            if (my_lobbies[i]) leave(my_lobbies[i]);
        char path[512];
        path_of(path, sizeof path, "user", my_id);
        unlink(path);
    }
}
API bool SteamAPI_RestartAppIfNecessary(uint32_t id) {
    logf_("RestartAppIfNecessary %s%.0f", "", id);
    return getenv("FAKE_STEAM_RESTART") != NULL;
}
API void SteamAPI_RunCallbacks(void) {}
API int32_t SteamAPI_GetHSteamPipe(void) { return 7; }
API void SteamAPI_ManualDispatch_Init(void) { logf_("ManualDispatch_Init", NULL, 0); }
API void SteamAPI_ManualDispatch_RunFrame(int32_t pipe) {
    (void)pipe;
    for (int i = 0; i < CALLS; i++) {
        if (calls[i].handle && !calls[i].ready) {
            calls[i].ready = true;
            CallCompleted c = {calls[i].handle, calls[i].kind, (uint32_t)calls[i].size};
            push(703, &c, sizeof c);
        }
    }
    look_for_invite();
    receive_udp();
    if (stats_queued) {
        stats_queued = false;
        stats_ready = true;
        StatsReceived r = {app_id, 1, 76561197960287930ULL};
        push(1101, &r, sizeof r);
    }
}
API bool SteamAPI_ManualDispatch_GetNextCallback(int32_t pipe, CallbackMsg *msg) {
    if (pipe != 7 || q_head == q_tail) return false;
    memcpy(current, queue[q_head], sizeof current);
    msg->user = 1;
    msg->callback = queue_kind[q_head];
    msg->param = current;
    msg->size = queue_size[q_head];
    q_head = (q_head + 1) % 16;
    return true;
}
API void SteamAPI_ManualDispatch_FreeLastCallback(int32_t pipe) { (void)pipe; }
API bool SteamAPI_ManualDispatch_GetAPICallResult(int32_t pipe, uint64_t handle, void *out, int size,
                                                  int expected, bool *failed) {
    (void)pipe;
    for (int i = 0; i < CALLS; i++) {
        if (calls[i].handle == handle && calls[i].ready) {
            if (expected != calls[i].kind) return false;
            memcpy(out, calls[i].data, size < calls[i].size ? size : calls[i].size);
            *failed = false;
            calls[i].handle = 0;
            return true;
        }
    }
    return false;
}

#define MULTI() (running && dir_ ? (void *)&self_token : NULL)
API void *SteamAPI_SteamUser_v023(void) { return running ? &self_token : NULL; }
API void *SteamAPI_SteamMatchmaking_v009(void) { return MULTI(); }
API void *SteamAPI_SteamNetworkingMessages_SteamAPI_v002(void) { return MULTI(); }
API void *SteamAPI_SteamNetworkingUtils_SteamAPI_v004(void) { return MULTI(); }

API uint64_t SteamAPI_ISteamUser_GetSteamID(void *self) {
    (void)self;
    return my_id;
}
API const char *SteamAPI_ISteamFriends_GetFriendPersonaName(void *self, uint64_t id) {
    (void)self;
    static char name[128];
    name[0] = 0;
    if (dir_) user_port(id, name, sizeof name);
    return name;
}
API void SteamAPI_ISteamFriends_ActivateGameOverlayInviteDialog(void *self, uint64_t lobby) {
    (void)self;
    logf_("ActivateGameOverlayInviteDialog %s%.0f", "", (double)(lobby % 1000000));
    FakeSteam_SetOverlay(1);
}
API void FakeSteam_Invite(uint64_t lobby, uint64_t friend_) {
    LobbyJoinRequested r = {lobby, friend_};
    push(333, &r, sizeof r);
}
API void SteamAPI_ISteamNetworkingUtils_InitRelayNetworkAccess(void *self) { (void)self; }

API uint64_t SteamAPI_ISteamMatchmaking_CreateLobby(void *self, int type, int max) {
    (void)self;
    uint64_t lobby = 109775240000000000ULL + (my_id % 10000) * 100 + (uint64_t)(++lobbies_made);
    Data d = {0};
    char text[32];
    snprintf(text, sizeof text, "%llu", (unsigned long long)my_id);
    set(&d, "_owner", text);
    snprintf(text, sizeof text, "%d", max);
    set(&d, "_max", text);
    snprintf(text, sizeof text, "%d", type);
    set(&d, "_type", text);
    write_data(lobby, &d);
    write_members(lobby, &my_id, 1);
    remember_lobby(lobby, true);
    logf_("CreateLobby type=%s%.0f", "", type);
    LobbyCreated r = {getenv("FAKE_STEAM_NO_LOBBIES") ? 2 : 1, lobby};
    return call_result(513, &r, sizeof r);
}
API bool SteamAPI_ISteamMatchmaking_SetLobbyData(void *self, uint64_t lobby, const char *key,
                                                 const char *value) {
    (void)self;
    Data d;
    if (!read_data(lobby, &d) || strtoull(get(&d, "_owner"), NULL, 10) != my_id) return false;
    set(&d, key, value);
    write_data(lobby, &d);
    return true;
}
API const char *SteamAPI_ISteamMatchmaking_GetLobbyData(void *self, uint64_t lobby, const char *key) {
    (void)self;
    static char value[256];
    Data d;
    value[0] = 0;
    if (read_data(lobby, &d)) snprintf(value, sizeof value, "%s", get(&d, key));
    return value;
}

static char filter_key[8][64], filter_value[8][256];
static int n_filters;
static uint64_t found[64];
static int n_found;

API void SteamAPI_ISteamMatchmaking_AddRequestLobbyListStringFilter(void *self, const char *key,
                                                                   const char *value, int cmp) {
    (void)self;
    (void)cmp;
    if (n_filters < 8) {
        snprintf(filter_key[n_filters], 64, "%s", key);
        snprintf(filter_value[n_filters], 256, "%s", value);
        n_filters++;
    }
}
API void SteamAPI_ISteamMatchmaking_AddRequestLobbyListDistanceFilter(void *self, int distance) {
    (void)self;
    (void)distance;
}
API uint64_t SteamAPI_ISteamMatchmaking_RequestLobbyList(void *self) {
    (void)self;
    n_found = 0;
    DIR *dd = dir_ ? opendir(dir_) : NULL;
    struct dirent *e;
    while (dd && (e = readdir(dd)) && n_found < 64) {
        unsigned long long lobby;
        if (sscanf(e->d_name, "lobby_%llu", &lobby) != 1 || strchr(e->d_name, '.')) continue;
        Data d;
        uint64_t ids[4];
        if (!read_data(lobby, &d) || read_members(lobby, ids, 4) == 0) continue;
        if (strcmp(get(&d, "_type"), "2") != 0 && strcmp(get(&d, "_type"), "1") != 0) continue;
        bool ok = true;
        for (int i = 0; i < n_filters; i++)
            if (strcmp(get(&d, filter_key[i]), filter_value[i]) != 0) ok = false;
        if (ok) found[n_found++] = lobby;
    }
    if (dd) closedir(dd);
    n_filters = 0;
    logf_("RequestLobbyList %s%.0f", "", n_found);
    LobbyMatchList r = {(uint32_t)n_found};
    return call_result(510, &r, sizeof r);
}
API uint64_t SteamAPI_ISteamMatchmaking_GetLobbyByIndex(void *self, int i) {
    (void)self;
    return i >= 0 && i < n_found ? found[i] : 0;
}
API uint64_t SteamAPI_ISteamMatchmaking_JoinLobby(void *self, uint64_t lobby) {
    (void)self;
    Data d;
    uint64_t ids[256];
    uint32_t response = 1;
    int n = read_members(lobby, ids, 255);
    if (!read_data(lobby, &d) || n == 0) {
        response = 2;
    } else if (n >= atoi(get(&d, "_max"))) {
        response = 4;
    } else {
        ids[n++] = my_id;
        write_members(lobby, ids, n);
        remember_lobby(lobby, true);
    }
    logf_("JoinLobby %s%.0f", "", response);
    LobbyEnter r = {lobby, 0, false, response};
    return call_result(504, &r, sizeof r);
}
API void SteamAPI_ISteamMatchmaking_LeaveLobby(void *self, uint64_t lobby) {
    (void)self;
    logf_("LeaveLobby", NULL, 0);
    if (dir_) leave(lobby);
}
API int SteamAPI_ISteamMatchmaking_GetNumLobbyMembers(void *self, uint64_t lobby) {
    (void)self;
    uint64_t ids[256];
    return read_members(lobby, ids, 256);
}
API uint64_t SteamAPI_ISteamMatchmaking_GetLobbyMemberByIndex(void *self, uint64_t lobby, int i) {
    (void)self;
    uint64_t ids[256];
    int n = read_members(lobby, ids, 256);
    return i >= 0 && i < n ? ids[i] : 0;
}
API int SteamAPI_ISteamMatchmaking_GetLobbyMemberLimit(void *self, uint64_t lobby) {
    (void)self;
    Data d;
    return read_data(lobby, &d) ? atoi(get(&d, "_max")) : 0;
}
API uint64_t SteamAPI_ISteamMatchmaking_GetLobbyOwner(void *self, uint64_t lobby) {
    (void)self;
    Data d;
    return read_data(lobby, &d) ? strtoull(get(&d, "_owner"), NULL, 10) : 0;
}

API void SteamAPI_SteamNetworkingIdentity_SetSteamID64(Identity *self, uint64_t id) {
    memset(self, 0, sizeof *self);
    self->type = 16;
    self->size = 8;
    self->steam_id = id;
}
API uint64_t SteamAPI_SteamNetworkingIdentity_GetSteamID64(Identity *self) {
    return self->type == 16 ? self->steam_id : 0;
}
static int sends;
API int SteamAPI_ISteamNetworkingMessages_SendMessageToUser(void *self, const Identity *to,
                                                            const void *data, uint32_t size,
                                                            int flags, int channel) {
    (void)self;
    (void)flags;
    (void)channel;
    if (sock < 0 || size > 1500) return 2;
    int p = peer(to->steam_id);
    peers[p].accepted = true;
    int port = user_port(to->steam_id, NULL, 0);
    if (port == 0) {
        if (!peers[p].failed) {
            peers[p].failed = true;
            uint8_t info[320];
            memset(info, 0, sizeof info);
            memcpy(info, to, sizeof *to);
            snprintf((char *)info + 184, 128, "%s", "that Steam user isn't online");
            push(1252, info, sizeof info);
        }
        return 1;
    }
    peers[p].failed = false;
    uint8_t buf[1508];
    memcpy(buf, &my_id, 8);
    memcpy(buf + 8, data, size);
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(0x7f000001);
    a.sin_port = htons((uint16_t)port);
    sendto(sock, buf, size + 8, 0, (struct sockaddr *)&a, sizeof a);
    if (++sends == 1) logf_("SendMessageToUser (first)", NULL, 0);
    return 1;
}
static void release(NetMessage *m) {
    free(m->data);
    free(m);
}
API void SteamAPI_SteamNetworkingMessage_t_Release(NetMessage *m) {
    if (m && m->release) m->release(m);
}
API int SteamAPI_ISteamNetworkingMessages_ReceiveMessagesOnChannel(void *self, int channel,
                                                                  NetMessage **out, int max) {
    (void)self;
    if (channel != 0) return 0;
    receive_udp();
    int n = 0, kept = 0;
    for (int i = 0; i < n_held; i++) {
        int p = peer(held[i].from);
        if (n < max && peers[p].accepted) {
            NetMessage *m = calloc(1, sizeof *m);
            m->data = held[i].data;
            m->size = held[i].size;
            m->peer.type = 16;
            m->peer.size = 8;
            m->peer.steam_id = held[i].from;
            m->release = release;
            out[n++] = m;
        } else {
            held[kept++] = held[i];
        }
    }
    n_held = kept;
    return n;
}
API bool SteamAPI_ISteamNetworkingMessages_AcceptSessionWithUser(void *self, const Identity *who) {
    (void)self;
    int p = peer(who->steam_id);
    peers[p].accepted = true;
    logf_("AcceptSessionWithUser %s%.0f", "", (double)(who->steam_id % 1000));
    return true;
}
API bool SteamAPI_ISteamNetworkingMessages_CloseSessionWithUser(void *self, const Identity *who) {
    (void)self;
    peers[peer(who->steam_id)].accepted = false;
    return true;
}

API void *SteamAPI_SteamUserStats_v013(void) { return running ? &self_token : NULL; }
API void *SteamAPI_SteamFriends_v018(void) { return running ? &self_token : NULL; }
API void *SteamAPI_SteamUtils_v011(void) { return running ? &self_token : NULL; }
API void *SteamAPI_SteamApps_v009(void) { return running ? &self_token : NULL; }
API void *SteamAPI_SteamRemoteStorage_v016(void) { return running ? &self_token : NULL; }

API bool SteamAPI_ISteamUserStats_SetAchievement(void *self, const char *name) {
    (void)self;
    int i = find(ach_names, n_ach, name);
    if (i < 0 || !stats_ready) return false;
    ach_done[i] = true;
    logf_("SetAchievement %s", name, 0);
    return true;
}
API bool SteamAPI_ISteamUserStats_GetAchievement(void *self, const char *name, bool *got) {
    (void)self;
    int i = find(ach_names, n_ach, name);
    if (i < 0 || !stats_ready) return false;
    *got = ach_done[i];
    return true;
}
API bool SteamAPI_ISteamUserStats_ClearAchievement(void *self, const char *name) {
    (void)self;
    int i = find(ach_names, n_ach, name);
    if (i < 0) return false;
    ach_done[i] = false;
    logf_("ClearAchievement %s", name, 0);
    return true;
}
API bool SteamAPI_ISteamUserStats_IndicateAchievementProgress(void *self, const char *name,
                                                              uint32_t cur, uint32_t max) {
    (void)self;
    (void)max;
    logf_("IndicateAchievementProgress %s %.0f", name, cur);
    return find(ach_names, n_ach, name) >= 0;
}
API uint32_t SteamAPI_ISteamUserStats_GetNumAchievements(void *self) {
    (void)self;
    return (uint32_t)n_ach;
}
API const char *SteamAPI_ISteamUserStats_GetAchievementName(void *self, uint32_t i) {
    (void)self;
    return i < (uint32_t)n_ach ? ach_names[i] : NULL;
}
API bool SteamAPI_ISteamUserStats_GetStatInt32(void *self, const char *name, int32_t *out) {
    (void)self;
    int i = find(stat_names, n_stats, name);
    if (i < 0 || stat_kind[i] != 'i' || !stats_ready) return false;
    *out = (int32_t)stat_value[i];
    return true;
}
API bool SteamAPI_ISteamUserStats_GetStatFloat(void *self, const char *name, float *out) {
    (void)self;
    int i = find(stat_names, n_stats, name);
    if (i < 0 || stat_kind[i] != 'f' || !stats_ready) return false;
    *out = (float)stat_value[i];
    return true;
}
API bool SteamAPI_ISteamUserStats_SetStatInt32(void *self, const char *name, int32_t v) {
    (void)self;
    int i = find(stat_names, n_stats, name);
    if (i < 0 || stat_kind[i] != 'i' || !stats_ready) return false;
    stat_value[i] = v;
    logf_("SetStatInt32 %s %.0f", name, v);
    return true;
}
API bool SteamAPI_ISteamUserStats_SetStatFloat(void *self, const char *name, float v) {
    (void)self;
    int i = find(stat_names, n_stats, name);
    if (i < 0 || stat_kind[i] != 'f' || !stats_ready) return false;
    stat_value[i] = v;
    logf_("SetStatFloat %s %g", name, v);
    return true;
}
API bool SteamAPI_ISteamUserStats_StoreStats(void *self) {
    (void)self;
    logf_("StoreStats %s%.0f", "", ++stores);
    return true;
}
API bool SteamAPI_ISteamUserStats_ResetAllStats(void *self, bool achievements) {
    (void)self;
    for (int i = 0; i < n_stats; i++) stat_value[i] = 0;
    if (achievements)
        for (int i = 0; i < n_ach; i++) ach_done[i] = false;
    logf_("ResetAllStats %s%.0f", "", achievements);
    return true;
}

API const char *SteamAPI_ISteamFriends_GetPersonaName(void *self) {
    (void)self;
    const char *name = getenv("FAKE_STEAM_NAME");
    return name ? name : "Fake Player";
}
API void FakeSteam_SetOverlay(int open) {
    OverlayActivated o = {(uint8_t)(open ? 1 : 0), true, app_id, 0};
    push(331, &o, sizeof o);
}
API void SteamAPI_ISteamFriends_ActivateGameOverlay(void *self, const char *dialog) {
    (void)self;
    logf_("ActivateGameOverlay %s", dialog, 0);
    FakeSteam_SetOverlay(1);
}
API void SteamAPI_ISteamFriends_ActivateGameOverlayToStore(void *self, uint32_t id, int flag) {
    (void)self;
    (void)flag;
    logf_("ActivateGameOverlayToStore %s%.0f", "", id);
}
API void SteamAPI_ISteamFriends_ActivateGameOverlayToWebPage(void *self, const char *url, int mode) {
    (void)self;
    (void)mode;
    logf_("ActivateGameOverlayToWebPage %s", url, 0);
}
API uint32_t SteamAPI_ISteamUtils_GetAppID(void *self) {
    (void)self;
    return app_id;
}
API bool SteamAPI_ISteamUtils_IsOverlayEnabled(void *self) {
    (void)self;
    return true;
}
API bool SteamAPI_ISteamUtils_IsSteamInBigPictureMode(void *self) {
    (void)self;
    return false;
}
API const char *SteamAPI_ISteamApps_GetCurrentGameLanguage(void *self) {
    (void)self;
    return "english";
}
/* Steam Cloud: on for the account; on for the game when FAKE_STEAM_CLOUD is set. */
API bool SteamAPI_ISteamRemoteStorage_IsCloudEnabledForAccount(void *self) {
    (void)self;
    return true;
}
API bool SteamAPI_ISteamRemoteStorage_IsCloudEnabledForApp(void *self) {
    (void)self;
    return getenv("FAKE_STEAM_CLOUD") != NULL;
}
