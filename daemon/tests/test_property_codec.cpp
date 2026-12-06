// property_codec 검사 — SDK 링크 없이 돈다
#include "../src/property_codec.h"

#include <cmath>
#include <cstdio>
#include <string>
#include <vector>

#include "CRSDK/CrDeviceProperty.h"

static int g_failures = 0;

#define CHECK(cond)                                                     \
    do {                                                                \
        if (!(cond)) {                                                  \
            std::printf("FAIL %s:%d  %s\n", __FILE__, __LINE__, #cond); \
            ++g_failures;                                               \
        }                                                               \
    } while (0)

#define CHECK_NEAR(a, b, eps) CHECK(std::fabs((a) - (b)) < (eps))

using namespace lapsepilot::codec;

static uint32_t shutterRaw(uint32_t numerator, uint32_t denominator) {
    return (numerator << 16) | denominator;
}

static void testShutterShownAndTrueAreSeparate() {
    const ShutterValue s15 = decodeShutter(shutterRaw(150, 10));
    CHECK_NEAR(shutterSecondsShown(s15), 15.0, 1e-9);
    CHECK_NEAR(shutterSecondsTrue(s15), 16.0, 1e-9);   // 소니 15" = 실제 16초
    CHECK_NEAR(shutterEv(s15), 4.0, 1e-9);             // log2(16), log2(15) 아님
    CHECK(shutterDisplay(s15) == "15\"");

    CHECK_NEAR(shutterSecondsTrue(decodeShutter(shutterRaw(300, 10))), 32.0, 1e-9);
    CHECK_NEAR(shutterSecondsTrue(decodeShutter(shutterRaw(130, 10))), 12.699, 1e-3);
    CHECK_NEAR(shutterSecondsTrue(decodeShutter(shutterRaw(80, 10))), 8.0, 1e-9);

    const ShutterValue s125 = decodeShutter(shutterRaw(1, 125));
    CHECK_NEAR(shutterSecondsShown(s125), 1.0 / 125, 1e-12);
    CHECK_NEAR(shutterSecondsTrue(s125), 1.0 / 128, 1e-12);
    CHECK(shutterDisplay(s125) == "1/125");

    CHECK(shutterDisplay(decodeShutter(shutterRaw(5, 10))) == "0.5\"");
}

static void testBulb() {
    const ShutterValue bulb = decodeShutter(0);
    CHECK(bulb.isBulb);
    CHECK(shutterDisplay(bulb) == "BULB");
    CHECK(shutterSecondsTrue(bulb) == 0.0);
}

static void testFNumber() {
    const FNumberValue f56 = decodeFNumber(560);
    CHECK(f56.isValid);
    CHECK_NEAR(f56.f, 5.6, 1e-9);
    CHECK(fnumberDisplay(f56) == "f/5.6");
    CHECK(fnumberDisplay(decodeFNumber(800)) == "f/8");
    CHECK(!decodeFNumber(0xFFFE).isValid);
    CHECK(!decodeFNumber(0xFFFD).isValid);
}

static void testIso() {
    const IsoValue auto_ = decodeIso(0x00FFFFFF);
    CHECK(auto_.isAuto);
    CHECK(isoDisplay(auto_) == "ISO AUTO");
    const IsoValue ext = decodeIso(268475456);   // a7R4 목록의 ISO 40000 (확장)
    CHECK(ext.iso == 40000);
    CHECK(ext.isExtended);
    CHECK_NEAR(isoEv(decodeIso(400)), 2.0, 1e-9);
}

static void testDecodeValueJson() {
    const auto shutter = decodeValue(SCRSDK::CrDeviceProperty_ShutterSpeed, shutterRaw(150, 10));
    CHECK(shutter["seconds_shown"].get<double>() == 15.0);
    CHECK(shutter["seconds_true"].get<double>() == 16.0);
    CHECK(!shutter.contains("seconds"));   // 어느 쪽인지 모르는 이름은 안 쓴다

    CHECK(decodeValue(SCRSDK::CrDeviceProperty_ExposureProgramMode, SCRSDK::CrExposure_M_Manual)["display"] == "M");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_FocusMode, SCRSDK::CrFocus_MF)["display"] == "MF");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_ImageStabilizationSteadyShot, SCRSDK::CrImageStabilizationSteadyShot_Off)["display"] == "OFF");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_ImageStabilizationSteadyShot, SCRSDK::CrImageStabilizationSteadyShot_On)["display"] == "ON");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_FocusMode, SCRSDK::CrFocus_AF_C)["display"] == "AF-C");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_FileType, SCRSDK::CrFileType_RawJpeg)["display"] == "RAW+JPEG");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_PriorityKeySettings, 2)["display"] == "PC");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_DRO, SCRSDK::CrDRangeOptimizer_Off)["display"] == "OFF");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_WhiteBalance, SCRSDK::CrWhiteBalance_AWB)["display"] == "AWB");
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_DeviceOverheatingState,
                      SCRSDK::CrDeviceOverheatingState_PreOverheating)["display"] == "PRE");
    // 모르는 값은 숫자 그대로 보여준다
    CHECK(decodeValue(SCRSDK::CrDeviceProperty_DriveMode, 0x12345)["display"] == "0x12345");
}

static void testHexCode() {
    CHECK(hexCode(0x8208) == "0x8208");
    CHECK(hexCode(0x12) == "0x0012");
}

static void testParseValueList() {
    const uint8_t bytes[] = {0x10, 0x00, 0x20, 0x00};
    const std::vector<uint64_t> values = parseValueList(SCRSDK::CrDataType_UInt16Array, bytes, 4);
    CHECK(values.size() == 2);
    CHECK(values.size() == 2 && values[0] == 0x10 && values[1] == 0x20);
    CHECK(parseValueList(SCRSDK::CrDataType_UInt16Array, bytes, 3).empty());
    CHECK(parseValueList(SCRSDK::CrDataType_UInt16Array, nullptr, 4).empty());
}

static void testFailedIgnoresWarnings() {
    CHECK(!failed(SCRSDK::CrError_None));
    CHECK(failed(SCRSDK::CrError_Generic));
    CHECK(failed(SCRSDK::CrError_Api_InvalidCalled));
    // 주의(0x20000 이상)는 실패가 아니다 — 카메라는 성공하고도 이걸 같이 준다
    CHECK(!failed(SCRSDK::CrWarning_Unknown));
    CHECK(!failed(SCRSDK::CrWarning_Frame_NotUpdated));
    CHECK(!failed(SCRSDK::CrWarning_Connect_Reconnecting));
}

int main() {
    testShutterShownAndTrueAreSeparate();
    testBulb();
    testFNumber();
    testIso();
    testDecodeValueJson();
    testHexCode();
    testParseValueList();
    testFailedIgnoresWarnings();
    if (g_failures == 0) {
        std::printf("codec_tests: all passed\n");
        return 0;
    }
    std::printf("codec_tests: %d failure(s)\n", g_failures);
    return 1;
}
