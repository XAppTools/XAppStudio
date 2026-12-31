#include "CFamily.h"
#include <optional>
#include <stdexcept>
#include <string>
#include <vector>

int fixture_cpp_check(void) {
    const std::vector<int> values{3, 5, 7};
    const std::optional<int> total = fixture_c_sum(values.data(), values.size());
    try {
        throw std::runtime_error(std::string("C++ total: ") + std::to_string(total.value()));
    } catch (const std::runtime_error &error) {
        return std::string(error.what()) == "C++ total: 15";
    }
}
