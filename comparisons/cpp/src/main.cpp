#include "drivers.hpp"
#include "host.hpp"
#include "records.hpp"
#include <csignal>
#include <unistd.h>

int main(int argc, char **argv) {
    using namespace comparison;
    std::signal(SIGPIPE, SIG_IGN);
    try {
        if (argc < 3)
            throw HostError{};
        const std::string_view command(argv[1]);
        if (command == "pipeline" && argc == 3) {
            write_host(STDOUT_FILENO,
                       run_pipeline(argv[2], read_input(STDIN_FILENO)).dump() + '\n');
            return 0;
        }
        if ((command != "records" && command != "query" && command != "recover") ||
            (command == "query" ? argc != 4 : argc != 3))
            throw HostError{};
        return records_command(command, argv[2], argc == 4 ? argv[3] : "");
    } catch (const ParseError &error) {
        try {
            write_host(STDERR_FILENO, error.reason + " at " + std::to_string(error.offset) + '\n');
        } catch (...) {
        }
        return 2;
    } catch (const HostError &error) {
        try {
            write_host(STDERR_FILENO, error.too_large ? "too large\n" : "io error\n");
        } catch (...) {
        }
        return 1;
    } catch (const std::exception &) {
        try {
            write_host(STDERR_FILENO, "io error\n");
        } catch (...) {
        }
        return 1;
    }
}
