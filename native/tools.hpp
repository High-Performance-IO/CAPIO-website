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

/// The options of the CAPIO server: RuntimeConfiguration::optionsJson.
char *capio_tools_options(bool *ok);

/// The settings of a CAPIO configuration file: RuntimeConfiguration::settingsJson.
char *capio_tools_settings(const char *text, size_t length, bool *ok);

/// The CAPIO configuration file with the given settings, `key=value`, each ended by a NUL:
/// RuntimeConfiguration::compose.
char *capio_tools_compose(const char *settings, size_t length, bool *ok);

/// Free a text that another function returned.
void capio_tools_free(char *text);
}

#endif // CAPIO_TOOLS_HPP
