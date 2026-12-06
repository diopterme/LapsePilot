// CrSDK 속성 숫자 코드 <-> 사람이 읽는 값 + EV 축 (계획 9.1장, Phase 2-1)
// SDK 함수를 부르지 않는 순수 계산 — 카메라 없이 검사한다
#ifndef LAPSEPILOT_PROPERTY_CODEC_H
#define LAPSEPILOT_PROPERTY_CODEC_H

#include <cstdint>
#include <string>
#include <vector>

#include <nlohmann/json.hpp>

#include "CRSDK/CrDefines.h"

namespace lapsepilot {
namespace codec {

// ShutterSpeed (UInt32): 상위 16bit 분자, 하위 16bit 분모. 0 = BULB
struct ShutterValue {
    uint16_t numerator;
    uint16_t denominator;
    bool isBulb;
};

ShutterValue decodeShutter(uint32_t raw);
// 카메라 표시값 (15" = 15.0). 화면에만 쓴다
double shutterSecondsShown(const ShutterValue& v);
// 실제 노출 (15" = 16.0). 계산은 전부 이걸로 한다. BULB면 0
double shutterSecondsTrue(const ShutterValue& v);
double shutterEv(const ShutterValue& v);           // log2(실제 노출)
std::string shutterDisplay(const ShutterValue& v);

// FNumber (UInt16): F값 x 100. 0xFFFD = 조리개 닫힘, 0xFFFE = "--"
struct FNumberValue {
    bool isValid;
    double f;
};

FNumberValue decodeFNumber(uint16_t raw);
double fnumberEv(const FNumberValue& v);           // 2 x log2(F)
std::string fnumberDisplay(const FNumberValue& v);

// IsoSensitivity (UInt32): 하위 24bit 값(AUTO = 0xFFFFFF), bit28-31 = 확장 표시
struct IsoValue {
    bool isAuto;
    uint32_t iso;
    bool isExtended;
};

IsoValue decodeIso(uint32_t raw);
double isoEv(const IsoValue& v);                   // log2(iso / 100)
std::string isoDisplay(const IsoValue& v);

// 속성 하나를 {"raw", "display", ...} 로 푼다. 모르는 속성·값은 display가 16진수
nlohmann::json decodeValue(uint32_t propertyCode, uint64_t raw);

// GetValues() 바이트 배열 -> 값 목록. 크기가 안 맞으면 빈 목록
std::vector<uint64_t> parseValueList(SCRSDK::CrDataType type, const uint8_t* data, uint32_t byteSize);

// SDK 오류·속성 코드를 "0x8208"처럼 — SDK 문서·헤더와 같은 표기라 그대로 찾아볼 수 있다
std::string hexCode(uint32_t code);

// SDK 반환 코드가 진짜 실패인가. CR_FAILED는 0이 아니면 전부 실패로 보지만,
// 카메라는 성공하고도 주의(0x20000 이상)를 같이 준다 — 그걸 실패로 읽으면 멀쩡한 명령을 되돌린다
bool failed(SCRSDK::CrError error);

}  // namespace codec
}  // namespace lapsepilot

#endif  // LAPSEPILOT_PROPERTY_CODEC_H
