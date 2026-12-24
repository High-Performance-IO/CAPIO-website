#ifndef CAPIO_TOOLS_HPP
#define CAPIO_TOOLS_HPP
#include <cstddef>

/**
 * What capio-tools uses of CAPIO-CL and CAPIO, for Rust (src/native.rs).
 *
 * Every function returns a text that the caller gives back to capio_tools_free, and sets `ok`: if it
 * is false, the text is the reason of the failure. No exception leaves them. They can be called from
 * any thread.
 */
extern "C" {

/// Read a CAPIO-CL document of any version, in YAML or JSON, and write it again with the latest one.
/// The text is a JSON object: `version`, the one of the document given, `document`, the new one as
/// JSON, and `yaml`, the same as the file to save.
char *capio_tools_workflow(const char *text, size_t length, bool *ok);

/// RuntimeConfiguration::writeTemplate: a YAML file with every option of the CAPIO server, its help and
/// its default.
char *capio_tools_configuration_template(bool *ok);

/// Make a RuntimeConfiguration from the content of a file and from overrides, `key=value`, each ended by
/// a NUL. The text is what RuntimeConfiguration::write writes: every value, as YAML.
char *capio_tools_configuration(const char *text, size_t length, const char *overrides,
                                size_t overrides_length, bool *ok);

/// The control protocol of the server (capio/common/control.hpp), as a JSON object: `protocol`, its
/// version, `self`, the target of a request for the server that reads it, `max_frame_size`,
/// `monitor_prefix`, how the name of a monitor in the tailnet starts, and `requests`, the code of each
/// by its name.
char *capio_tools_control(bool *ok);

/// Join a tailnet as a monitor of the machine `host_name`, in place of the node that there was, and
/// wait until it is done. Without a key, `show_login_url` gets the address where the user adds the
/// node, from another thread. The text is the name of the node.
char *capio_tools_tailnet_join(const char *control_url, const char *auth_key, const char *host_name,
                               const char *state_dir, void (*show_login_url)(const char *url),
                               bool *ok);

/// Leave the tailnet, if this process is in one.
void capio_tools_tailnet_leave();

/// The last lines that libtailscale logged, as a JSON array of texts: they tell how a join goes.
char *capio_tools_tailnet_log(bool *ok);

/// Built in place of tailscale_set_logfd in the tailnet node of CAPIO, which discards the logs (-1):
/// they go to the lines of capio_tools_tailnet_log instead.
int capio_tools_tailscale_set_logfd(int node, int fd);

/// The machines of the tailnet with a tag (all if it is empty) but the monitors, as a JSON array of
/// objects with `name` and `online`.
char *capio_tools_tailnet_servers(const char *tag, bool *ok);

/// Connect to a machine of the tailnet: a socket, which the caller closes, or -1.
int capio_tools_tailnet_dial(const char *host, unsigned int port);

/// Connect to a server with the MTCL backend, at the `host:port` where the backend listens, as a
/// monitor: a socket, which the caller closes, or -1. Frames go through it as in the tailnet.
int capio_tools_mtcl_connect(const char *address);

/// Free a text that another function returned.
void capio_tools_free(char *text);
}

#endif // CAPIO_TOOLS_HPP
