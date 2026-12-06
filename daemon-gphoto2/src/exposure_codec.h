// gphoto2 글자 값 <-> 소니 SDK 데몬과 같은 숫자 값 (daemon/src/property_codec.*)
// 서버는 두 데몬을 구별하지 않는다 -> raw 숫자와 풀어 주는 칸을 소니판과 똑같이 맞춘다
// 소니판 codec은 SDK 헤더를 끌어와서 여기서 못 쓴다 — 노출 세 요소만 같은 계산을 다시 둔다
#ifndef LAPSEPILOT_GP_EXPOSURE_CODEC_H
#define LAPSEPILOT_GP_EXPOSURE_CODEC_H

#include <cstdint>
#include <optional>
#include <string>

#include <nlohmann/json.hpp>

namespace lapsepilot {
namespace gp {

constexpr uint64_t kIsoAuto = 0xFFFFFF;

// 서버가 쓰는 이름: shutter_speed, f_number, iso
// "1/250" -> (1<<16)|250, "8" -> (80<<16)|10, "Bulb" -> 0 (소니 SDK와 같은 꼴)
std::optional<uint64_t> encode(const std::string& name, const std::string& text);

// {"raw", "display", "ev", ...} — 소니판 decodeValue와 같은 칸
nlohmann::json decode(const std::string& name, uint64_t raw);

// 셔터 raw -> 실제 노출 초 (15" = 16초). BULB·모름은 0
double shutterSecondsTrue(uint64_t raw);

// 점검 화면용. 서버(checks.rs)가 소니 SDK 숫자와 비교하는 값만 맞춘다
nlohmann::json exposureProgram(const std::string& text);   // M = 1
nlohmann::json focusMode(const std::string& text);         // MF = 1
std::optional<nlohmann::json> battery(const std::string& text);  // "80%" -> 80

}  // namespace gp
}  // namespace lapsepilot

#endif  // LAPSEPILOT_GP_EXPOSURE_CODEC_H
