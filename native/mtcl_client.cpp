// The connection of the monitor to a server with the MTCL backend, over MTCL itself: MTCL is in the
// headers that mtcl.hpp includes, so only this file includes it.
#include "tools.hpp"

#include <common/control.hpp>

// Without the thread of MTCL that polls the connections all the time: each one has a Carrier
#define SINGLE_IO_THREAD
#include <mtcl.hpp>

#include <algorithm>
#include <arpa/inet.h>
#include <atomic>
#include <chrono>
#include <cerrno>
#include <climits>
#include <cstdint>
#include <cstdlib>
#include <memory>
#include <mutex>
#include <poll.h>
#include <string>
#include <sys/socket.h>
#include <system_error>
#include <thread>
#include <fcntl.h>
#include <unistd.h>

namespace {

using namespace std::chrono_literals;

/// The threads that carry the frames of a connection. They end before MTCL does, at the exit.
std::atomic_int carriers{0};
std::atomic_bool stopping{false};

void start_mtcl() {
    static std::once_flag once;
    std::call_once(once, [] {
        MTCL::Manager::init("capio-monitor");
        // Called before the static objects of MTCL are destroyed
        std::atexit([] {
            stopping = true;
            for (int waits = 0; carriers > 0 && waits < 1000; ++waits) {
                std::this_thread::sleep_for(1ms);
            }
        });
    });
}

/// Read and drop what is left of a connection. @return whether the server closed it: MTCL frees it then
bool drain(MTCL::HandleUser &server) {
    size_t size = 0;
    while (!server.isClosed().first && server.probe(size, false) > 0) {
        if (size > CAPIO_CONTROL_MAX_FRAME_SIZE) {
            return false;
        }
        std::string dropped(size, '\0');
        MTCL::Request receiving;
        if (server.ireceive(dropped.data(), size, receiving) < 0) {
            return false;
        }
        for (int waits = 0; !MTCL::test(receiving); ++waits) {
            if (waits == 100) {
                return false;
            }
            std::this_thread::sleep_for(1ms);
        }
    }
    return server.isClosed().first;
}

/// Free the connections that a server closed after their Carrier ended: one that hangs does it late.
void reap() {
    static std::mutex one;
    const std::lock_guard guard(one);
    for (int count = 0; count < 100; ++count) {
        auto ended = MTCL::Manager::getNext(0us);
        if (!ended.isValid()) {
            return;
        }
        drain(ended); // if it is not closed yet, it comes again the next time
    }
}

/// Carries the frames of a socket to a server, and its replies back, until one of the two closes.
class Carrier {
    /// Counts the carriers. It is the first member, so that it goes after the handle of MTCL
    struct Counted {
        Counted() { ++carriers; }
        ~Counted() { --carriers; }
    } _counted;
    MTCL::HandleUser _server;
    const int _monitor; ///< our end of the socket

    /// @return whether the monitor closed its end, as it does when it waited for too long
    [[nodiscard]] bool _abandoned() const {
        pollfd end{_monitor, POLLRDHUP, 0};
        return stopping || (poll(&end, 1, 0) > 0 && end.revents != 0);
    }

    /// Wait until `ready`, for at most `limit`, more and more slowly. @return whether it is
    template <typename Ready>
    [[nodiscard]] bool _wait(const Ready &ready, const std::chrono::milliseconds limit) const {
        const auto deadline = std::chrono::steady_clock::now() + limit;
        for (auto pause = 20us; !ready(); pause = std::min<std::chrono::microseconds>(2 * pause, 2ms)) {
            if (_abandoned() || std::chrono::steady_clock::now() > deadline) {
                return false;
            }
            std::this_thread::sleep_for(pause);
        }
        return true;
    }

    [[nodiscard]] bool _read(void *data, const size_t size) const {
        return recv(_monitor, data, size, MSG_WAITALL) == static_cast<ssize_t>(size);
    }

    [[nodiscard]] bool _write(const char *data, size_t size) const {
        while (size > 0) {
            const ssize_t sent = ::send(_monitor, data, size, MSG_NOSIGNAL);
            if (sent <= 0) {
                return false;
            }
            data += sent;
            size -= static_cast<size_t>(sent);
        }
        return true;
    }

    /// Wait for the next message of the server: its size, 0 if the connection ended
    size_t _probe(const std::chrono::milliseconds limit) {
        size_t size = 0;
        bool ended  = false;
        const bool came = _wait(
            [&] {
                const ssize_t got = _server.probe(size, false);
                ended             = got == 0 || (got < 0 && errno != EWOULDBLOCK && errno != EAGAIN);
                return got > 0 || ended;
            },
            limit);
        return came && !ended ? size : 0;
    }

    /// Carry one request and its reply. @return false if the connection ended
    bool _exchange() {
        std::uint32_t length = 0;
        if (!_read(&length, sizeof(length)) || ntohl(length) > CAPIO_CONTROL_MAX_REQUEST_SIZE) {
            return false;
        }
        std::string request(ntohl(length), '\0');
        if (request.empty() || !_read(request.data(), request.size()) ||
            _server.send(request.data(), request.size()) != static_cast<ssize_t>(request.size())) {
            return false;
        }
        const size_t size = _probe(std::chrono::hours(1)); // the monitor gives up sooner
        if (size == 0 || size > CAPIO_CONTROL_MAX_FRAME_SIZE) {
            return false;
        }
        std::string reply(size, '\0');
        MTCL::Request receiving;
        if (_server.ireceive(reply.data(), size, receiving) < 0 ||
            !_wait([&] { return MTCL::test(receiving); }, std::chrono::hours(1)) ||
            receiving.count() != static_cast<ssize_t>(size)) {
            return false;
        }
        length = htonl(static_cast<std::uint32_t>(size));
        return _write(reinterpret_cast<const char *>(&length), sizeof(length)) &&
               _write(reply.data(), size);
    }

  public:
    Carrier(MTCL::HandleUser server, const int monitor)
        : _server(std::move(server)), _monitor(monitor) {}
    Carrier(const Carrier &)            = delete;
    Carrier &operator=(const Carrier &) = delete;

    void run() {
        while (!stopping && _exchange()) {
        }
        ::close(_monitor);
        // MTCL frees a connection when both sides have closed it
        _server.close();
        const auto deadline = std::chrono::steady_clock::now() + 1s;
        while (!drain(_server) && !stopping && std::chrono::steady_clock::now() < deadline) {
            std::this_thread::sleep_for(1ms);
        }
    }
};

/// A name that no other connection to a server has
std::string connection_name() {
    static std::atomic_uint count{0};
    char host[HOST_NAME_MAX + 1] = {};
    gethostname(host, HOST_NAME_MAX);
    return CAPIO_CONTROL_MTCL_PREFIX + std::string(host).substr(0, 30) + "-" +
           std::to_string(getpid()) + "-" + std::to_string(count++);
}

} // namespace

int capio_tools_mtcl_connect(const char *address) {
    start_mtcl();
    reap();
    // MTCL waits 100 ms for each try
    auto server = MTCL::Manager::connect(std::string("TCP:") + address, 5, 100);
    if (!server.isValid()) {
        return -1;
    }
    // The handshake of the servers: the size of the name, then the name
    const std::string name = connection_name();
    const size_t size      = name.size();
    int ends[2];
    if (server.send(&size, sizeof(size)) != static_cast<ssize_t>(sizeof(size)) ||
        server.send(name.data(), size) != static_cast<ssize_t>(size) ||
        socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, ends) != 0) {
        server.close();
        return -1;
    }
#ifdef __APPLE__
    fcntl(ends[0], F_SETFD, FD_CLOEXEC);
    fcntl(ends[1], F_SETFD, FD_CLOEXEC);
#endif
    try {
        auto carrier = std::make_shared<Carrier>(std::move(server), ends[0]);
        std::thread([carrier] { carrier->run(); }).detach();
    } catch (const std::system_error &) {
        ::close(ends[0]);
        ::close(ends[1]);
        return -1;
    }
    return ends[1];
}
