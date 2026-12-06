// exposure_codec 검사 — 카메라 없이 돈다. raw 숫자는 소니 SDK판과 같아야 한다 (daemon/tests/test_property_codec.cpp)
#include "../src/exposure_codec.h"

#include <cmath>
#include <cstdio>

static int g_failures = 0;

#define CHECK(cond)                                                     \
    do {                                                                \
        if (!(cond)) {                                                  \
            std::printf("FAIL %s:%d  %s\n", __FILE__, __LINE__, #cond); \
            ++g_failures;                                               \
        }                                                               \
    } while (0)

#define CHECK_NEAR(a, b, eps) CHECK(std::fabs((a) - (b)) < (eps))

using namespace lapsepilot::gp;

static uint64_t shutterRaw(uint64_t numerator, uint64_t denominator) {
    return (numerator << 16) | denominator;
}

static void testShutterMatchesSonySdk() {
    CHECK(encode("shutter_speed", "15") == shutterRaw(150, 10));
    CHECK(encode("shutter_speed", "8") == shutterRaw(80, 10));
    CHECK(encode("shutter_speed", "1/125") == shutterRaw(1, 125));
    CHECK(encode("shutter_speed", "0.5") == shutterRaw(5, 10));
    CHECK(encode("shutter_speed", "2.5s") == shutterRaw(25, 10));
    CHECK(encode("shutter_speed", "30\"") == shutterRaw(300, 10));
    CHECK(encode("shutter_speed", "Bulb") == 0u);
    CHECK(!encode("shutter_speed", "abc"));
    CHECK(!encode("shutter_speed", "1/0"));

    const auto s15 = decode("shutter_speed", shutterRaw(150, 10));
    CHECK(s15["display"] == "15\"");
    CHECK_NEAR(s15["seconds_shown"].get<double>(), 15.0, 1e-9);
    CHECK_NEAR(s15["seconds_true"].get<double>(), 16.0, 1e-9);   // 소니 15" = 실제 16초
    CHECK_NEAR(s15["ev"].get<double>(), 4.0, 1e-9);
    CHECK(decode("shutter_speed", shutterRaw(1, 125))["display"] == "1/125");
    CHECK(decode("shutter_speed", shutterRaw(5, 10))["display"] == "0.5\"");
    CHECK(decode("shutter_speed", 0)["display"] == "BULB");
    CHECK(decode("shutter_speed", 0)["is_bulb"] == true);
    CHECK_NEAR(shutterSecondsTrue(shutterRaw(80, 10)), 8.0, 1e-9);
    CHECK(shutterSecondsTrue(0) == 0.0);
}

static void testFNumber() {
    CHECK(encode("f_number", "f/5.6") == 560u);
    CHECK(encode("f_number", "5.6") == 560u);
    CHECK(encode("f_number", "F8") == 800u);
    CHECK(!encode("f_number", "f/--"));
    CHECK(decode("f_number", 800)["display"] == "f/8");
    CHECK_NEAR(decode("f_number", 560)["f"].get<double>(), 5.6, 1e-9);
    CHECK(decode("f_number", 0)["is_valid"] == false);
}

static void testIso() {
    CHECK(encode("iso", "Auto ISO") == kIsoAuto);
    CHECK(encode("iso", "100") == 100u);
    CHECK(encode("iso", "12800") == 12800u);
    CHECK(!encode("iso", "Multi Frame Noise Reduction"));
    CHECK(decode("iso", kIsoAuto)["display"] == "ISO AUTO");
    CHECK(decode("iso", 400)["display"] == "ISO 400");
    CHECK_NEAR(decode("iso", 400)["ev"].get<double>(), 2.0, 1e-9);
}

static void testStatusItemsUseServerNumbers() {
    CHECK(exposureProgram("M")["raw"] == 1);   // checks.rs EXPOSURE_PROGRAM_M
    CHECK(exposureProgram("A")["raw"] != 1);
    CHECK(exposureProgram("A")["display"] == "A");
    CHECK(focusMode("Manual")["raw"] == 1);    // checks.rs FOCUS_MF
    CHECK(focusMode("Manual")["display"] == "MF");
    CHECK(focusMode("AF-C")["raw"] != 1);
    CHECK(battery("80%").value()["raw"] == 80);
    CHECK(!battery("unknown"));
}

int main() {
    testShutterMatchesSonySdk();
    testFNumber();
    testIso();
    testStatusItemsUseServerNumbers();
    if (g_failures == 0) {
        std::printf("gp_codec_tests: all passed\n");
    }
    return g_failures == 0 ? 0 : 1;
}
