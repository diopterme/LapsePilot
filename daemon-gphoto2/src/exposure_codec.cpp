#include "exposure_codec.h"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstdlib>

namespace lapsepilot {
namespace gp {

namespace {

using json = nlohmann::json;

constexpr double kIsoBase = 100.0;
constexpr double kStopsPerThird = 3.0;
constexpr int kShutterTenths = 10;     // 소니 SDK는 1초 이상·소수 셔터를 10분의 1초로 적는다
constexpr double kFNumberScale = 100.0;
constexpr uint64_t kProgramM = 1;      // checks.rs EXPOSURE_PROGRAM_M
constexpr uint64_t kFocusMf = 1;       // checks.rs FOCUS_MF
constexpr uint64_t kNotThat = 0;       // M·MF가 아닌 값. 서버는 같은지만 본다

std::string lower(std::string s) {
    std::transform(s.begin(), s.end(), s.begin(), [](unsigned char c) { return std::tolower(c); });
    return s;
}

std::string trim(const std::string& s, const char* junk) {
    const size_t begin = s.find_first_not_of(junk);
    if (begin == std::string::npos) {
        return "";
    }
    return s.substr(begin, s.find_last_not_of(junk) - begin + 1);
}

// 글자 전체가 숫자여야 한다 ("1/3 EV" 같은 것은 거른다)
std::optional<double> number(const std::string& s) {
    if (s.empty()) {
        return std::nullopt;
    }
    char* end = nullptr;
    const double v = std::strtod(s.c_str(), &end);
    if (end != s.c_str() + s.size() || !std::isfinite(v) || v <= 0.0) {
        return std::nullopt;
    }
    return v;
}

std::string trimmedDecimal(double value) {
    char buf[32];
    std::snprintf(buf, sizeof(buf), "%.1f", value);
    std::string s(buf);
    if (s.size() > 2 && s.compare(s.size() - 2, 2, ".0") == 0) {
        s.erase(s.size() - 2);
    }
    return s;
}

std::optional<uint64_t> encodeShutter(const std::string& text) {
    const std::string t = trim(lower(text), " \t\"s");
    if (t == "bulb") {
        return 0;
    }
    const size_t slash = t.find('/');
    if (slash != std::string::npos) {
        const auto num = number(t.substr(0, slash));
        const auto den = number(t.substr(slash + 1));
        if (!num || !den || *num > 0xFFFF || *den > 0xFFFF) {
            return std::nullopt;
        }
        return (static_cast<uint64_t>(*num) << 16) | static_cast<uint64_t>(*den);
    }
    const auto seconds = number(t);
    if (!seconds) {
        return std::nullopt;
    }
    const auto tenths = static_cast<uint64_t>(std::llround(*seconds * kShutterTenths));
    if (tenths == 0 || tenths > 0xFFFF) {
        return std::nullopt;
    }
    return (tenths << 16) | kShutterTenths;
}

std::optional<uint64_t> encodeFNumber(const std::string& text) {
    std::string t = trim(lower(text), " \t");
    if (t.rfind("f/", 0) == 0) {
        t.erase(0, 2);
    } else if (t.rfind("f", 0) == 0) {
        t.erase(0, 1);
    }
    const auto f = number(t);
    if (!f) {
        return std::nullopt;
    }
    return static_cast<uint64_t>(std::llround(*f * kFNumberScale));
}

std::optional<uint64_t> encodeIso(const std::string& text) {
    const std::string t = trim(lower(text), " \t");
    if (t.find("auto") != std::string::npos) {
        return kIsoAuto;
    }
    const auto iso = number(t);   // "Multi Frame NR" 같은 숫자 아닌 칸은 버린다
    if (!iso || *iso != std::floor(*iso)) {
        return std::nullopt;
    }
    return static_cast<uint64_t>(*iso);
}

double shutterSecondsShown(uint64_t raw) {
    const auto num = static_cast<double>((raw >> 16) & 0xFFFF);
    const auto den = static_cast<double>(raw & 0xFFFF);
    return (raw == 0 || den == 0) ? 0.0 : num / den;
}

json decodeShutter(uint64_t raw) {
    const double shown = shutterSecondsShown(raw);
    const double secondsTrue = shutterSecondsTrue(raw);
    const uint64_t num = (raw >> 16) & 0xFFFF;
    std::string display = "BULB";
    if (raw != 0) {
        display = (shown >= 1.0 || num > 1) ? trimmedDecimal(shown) + "\"" : "1/" + std::to_string(raw & 0xFFFF);
    }
    return {{"raw", raw},
            {"display", display},
            {"is_bulb", raw == 0},
            {"seconds_shown", shown},
            {"seconds_true", secondsTrue},
            {"ev", secondsTrue > 0.0 ? std::log2(secondsTrue) : 0.0}};
}

json decodeFNumber(uint64_t raw) {
    const bool valid = raw != 0;
    const double f = raw / kFNumberScale;
    return {{"raw", raw},
            {"display", valid ? "f/" + trimmedDecimal(f) : "f/--"},
            {"is_valid", valid},
            {"f", valid ? f : 0.0},
            {"ev", valid ? 2.0 * std::log2(f) : 0.0}};
}

json decodeIso(uint64_t raw) {
    const bool isAuto = raw == kIsoAuto;
    return {{"raw", raw},
            {"display", isAuto ? std::string("ISO AUTO") : "ISO " + std::to_string(raw)},
            {"is_auto", isAuto},
            {"is_extended", false},   // gphoto2는 확장 감도를 따로 표시하지 않는다
            {"iso", raw},
            {"ev", (isAuto || raw == 0) ? 0.0 : std::log2(raw / kIsoBase)}};
}

}  // namespace

std::optional<uint64_t> encode(const std::string& name, const std::string& text) {
    if (name == "shutter_speed") {
        return encodeShutter(text);
    }
    if (name == "f_number") {
        return encodeFNumber(text);
    }
    if (name == "iso") {
        return encodeIso(text);
    }
    return std::nullopt;
}

json decode(const std::string& name, uint64_t raw) {
    if (name == "shutter_speed") {
        return decodeShutter(raw);
    }
    if (name == "f_number") {
        return decodeFNumber(raw);
    }
    if (name == "iso") {
        return decodeIso(raw);
    }
    return {{"raw", raw}, {"display", std::to_string(raw)}};
}

double shutterSecondsTrue(uint64_t raw) {
    const double shown = shutterSecondsShown(raw);
    if (shown <= 0.0) {
        return 0.0;
    }
    // 표시값은 반올림된 옛 숫자다. 실제 노출은 1/3스톱 격자 위에 있다 (overhead_tool 실측)
    return std::pow(2.0, std::round(std::log2(shown) * kStopsPerThird) / kStopsPerThird);
}

json exposureProgram(const std::string& text) {
    const bool isM = trim(lower(text), " \t") == "m";
    return {{"raw", isM ? kProgramM : kNotThat}, {"display", isM ? std::string("M") : text}};
}

json focusMode(const std::string& text) {
    const std::string t = trim(lower(text), " \t");
    const bool isMf = t == "manual" || t == "mf";
    return {{"raw", isMf ? kFocusMf : kNotThat}, {"display", isMf ? std::string("MF") : text}};
}

std::optional<json> battery(const std::string& text) {
    const auto percent = number(trim(text, " \t%"));
    if (!percent) {
        return std::nullopt;
    }
    const auto raw = static_cast<uint64_t>(*percent);
    return json{{"raw", raw}, {"display", std::to_string(raw)}};
}

}  // namespace gp
}  // namespace lapsepilot
