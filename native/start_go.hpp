#ifndef CAPIO_TOOLS_START_GO_HPP
#define CAPIO_TOOLS_START_GO_HPP

/**
 * Start the Go runtime of libtailscale, once. It must be called before any function of libtailscale.
 *
 * A Go library starts itself when the program is loaded, with the arguments that glibc gives to the
 * functions of .init_array. musl gives them none, and the program would crash before its main. So
 * they are not in .init_array, and are called here. This also leaves Go out of a program that does
 * not join a tailnet.
 */
void start_go();

#endif // CAPIO_TOOLS_START_GO_HPP
