// What the monitor uses of CAPIO: the requests of the control service, the configuration as the
// server resolves it, and the node in the tailnet.
#include "answer.hpp"
#include "start_go.hpp"
#include "tools.hpp"

#include <common/control.hpp>
#include <remote/tailnet_node.hpp>
#include <remote/tailnet_status.hpp>
#include <utils/runtime_configuration.hpp>

#include <jsoncons/json.hpp>

#include <iterator>
#include <memory>
#include <mutex>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>

namespace {

constexpr std::pair<const char *, int> REQUESTS[] = {
    {"HELLO", CAPIO_CONTROL_REQUEST_HELLO},     {"INFO", CAPIO_CONTROL_REQUEST_INFO},
    {"PEERS", CAPIO_CONTROL_REQUEST_PEERS},     {"CLIENTS", CAPIO_CONTROL_REQUEST_CLIENTS},
    {"FILES", CAPIO_CONTROL_REQUEST_FILES},     {"WAITERS", CAPIO_CONTROL_REQUEST_WAITERS},
    {"PING", CAPIO_CONTROL_REQUEST_PING},       {"PROBE", CAPIO_CONTROL_REQUEST_PROBE},
    {"COMMIT", CAPIO_CONTROL_REQUEST_COMMIT},   {"RELEASE", CAPIO_CONTROL_REQUEST_RELEASE},
    {"HISTORY", CAPIO_CONTROL_REQUEST_HISTORY}, {"CONFIG", CAPIO_CONTROL_REQUEST_CONFIG},
    {"READ", CAPIO_CONTROL_REQUEST_READ},
};
static_assert(std::size(REQUESTS) == CAPIO_CONTROL_NR_REQUESTS,
              "CAPIO has other control requests: update this table, and Request in protocol.rs");

/// How many monitors of one user may be in the tailnet from this machine
constexpr int MAX_NODES = 9;

/// The node of this process: a dial may still use it when another takes its place
std::mutex node_lock;
std::shared_ptr<TailnetNode> node;

std::shared_ptr<TailnetNode> current() {
    const std::lock_guard guard(node_lock);
    return node;
}

} // namespace

char *capio_tools_control(bool *ok) {
    return answer(ok, [] {
        jsoncons::json requests;
        for (const auto &[name, code] : REQUESTS) {
            requests[name] = code;
        }
        jsoncons::json control;
        control["protocol"]       = CAPIO_CONTROL_PROTOCOL_VERSION;
        control["self"]           = CAPIO_CONTROL_TARGET_SELF;
        control["max_frame_size"] = CAPIO_CONTROL_MAX_FRAME_SIZE;
        control["monitor_prefix"] = CAPIO_MONITOR_HOSTNAME_PREFIX;
        control["requests"]       = std::move(requests);
        return control.to_string();
    });
}

char *capio_tools_resolve(const char *file, const char *overrides, const size_t length, bool *ok) {
    return answer(ok, [&] {
        auto settings = split(overrides, length);
        // The directory is one of the machines of the servers: it need not be on this one
        settings.emplace_back("capio.root=");
        const std::string path = file;
        return RuntimeConfiguration(path.empty() ? std::nullopt : std::make_optional(path), settings)
            .json(false);
    });
}

char *capio_tools_tailnet_join(const char *control_url, const char *auth_key, const char *host_name,
                               const char *state_dir, void (*show_login_url)(const char *url),
                               bool *ok) {
    return answer(ok, [&] {
        start_go();
        capio_tools_tailnet_leave();
        const auto name = CAPIO_MONITOR_HOSTNAME_PREFIX + tailnet_hostname_from(host_name);
        for (int count = 1;; ++count) {
            // Another monitor may run here: each one is a node of its own
            const auto own = count == 1 ? name : name + "-" + std::to_string(count);
            try {
                auto joined = std::make_shared<TailnetNode>(
                    control_url, auth_key, own, state_dir,
                    [show_login_url](const std::string &url) { show_login_url(url.c_str()); });
                const std::lock_guard guard(node_lock);
                node = std::move(joined);
                return own;
            } catch (const TailnetIdentityInUse &) {
                if (count == MAX_NODES) {
                    throw std::runtime_error("too many monitors run on this machine");
                }
            }
        }
    });
}

void capio_tools_tailnet_leave() {
    std::shared_ptr<TailnetNode> last;
    const std::lock_guard guard(node_lock);
    last.swap(node);
    if (last != nullptr) {
        last->leave();
    }
}

char *capio_tools_tailnet_servers(const char *tag, bool *ok) {
    return answer(ok, [&] {
        const auto joined = current();
        if (joined == nullptr) {
            throw std::runtime_error("not in the tailnet");
        }
        jsoncons::json list(jsoncons::json_array_arg);
        for (const auto &peer : parse_tailnet_status(joined->status(), tag)) {
            jsoncons::json entry;
            entry["name"]   = peer.name;
            entry["online"] = peer.online;
            list.push_back(std::move(entry));
        }
        return list.to_string();
    });
}

int capio_tools_tailnet_dial(const char *host, const unsigned int port) {
    const auto joined = current();
    return joined == nullptr ? -1 : joined->dial(host, port);
}
