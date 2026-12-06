#include "property_codec.h"

#include <cmath>
#include <cstdio>
#include <cstring>

#include "CRSDK/CrDeviceProperty.h"

namespace lapsepilot {
namespace codec {

namespace {

using json = nlohmann::json;

constexpr uint32_t kIsoValueMask = 0x00FFFFFF;
constexpr double kIsoBase = 100.0;
constexpr double kStopsPerThird = 3.0;

std::string trimmedDecimal(double value) {
    char buf[32];
    std::snprintf(buf, sizeof(buf), "%.1f", value);
    std::string s(buf);
    if (s.size() > 2 && s.compare(s.size() - 2, 2, ".0") == 0) {
        s.erase(s.size() - 2);
    }
    return s;
}

std::string hex(uint64_t raw) {
    char buf[24];
    std::snprintf(buf, sizeof(buf), "0x%llX", static_cast<unsigned long long>(raw));
    return buf;
}

std::string exposureProgramLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrExposure_M_Manual: return "M";
        case SCRSDK::CrExposure_P_Auto: return "P";
        case SCRSDK::CrExposure_A_AperturePriority: return "A";
        case SCRSDK::CrExposure_S_ShutterSpeedPriority: return "S";
        default: return hex(raw);
    }
}

std::string focusModeLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrFocus_MF: return "MF";
        case SCRSDK::CrFocus_AF_S: return "AF-S";
        case SCRSDK::CrFocus_AF_C: return "AF-C";
        case SCRSDK::CrFocus_AF_A: return "AF-A";
        case SCRSDK::CrFocus_DMF: return "DMF";
        default: return hex(raw);
    }
}

std::string fileTypeLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrFileType_Jpeg: return "JPEG";
        case SCRSDK::CrFileType_Raw: return "RAW";
        case SCRSDK::CrFileType_RawJpeg: return "RAW+JPEG";
        default: return hex(raw);
    }
}

std::string storeDestinationLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrStillImageStoreDestination_HostPC: return "PC";
        case SCRSDK::CrStillImageStoreDestination_MemoryCard: return "CARD";
        case SCRSDK::CrStillImageStoreDestination_HostPCAndMemoryCard: return "PC+CARD";
        default: return hex(raw);
    }
}

std::string rawJPcSaveLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrPropertyRAWJPCSaveImage_RAWAndJPEG: return "RAW+JPEG";
        case SCRSDK::CrPropertyRAWJPCSaveImage_JPEGOnly: return "JPEG";
        case SCRSDK::CrPropertyRAWJPCSaveImage_RAWOnly: return "RAW";
        default: return hex(raw);
    }
}

std::string droLabel(uint64_t raw) {
    return raw == SCRSDK::CrDRangeOptimizer_Off ? "OFF" : hex(raw);
}

std::string longExposureNrLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrLongExposureNR_Off: return "OFF";
        case SCRSDK::CrLongExposureNR_On: return "ON";
        default: return hex(raw);
    }
}

std::string steadyShotLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrImageStabilizationSteadyShot_Off: return "OFF";
        case SCRSDK::CrImageStabilizationSteadyShot_On: return "ON";
        default: return hex(raw);
    }
}

std::string powerSourceLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrPowerSource_DC: return "DC";
        case SCRSDK::CrPowerSource_Battery: return "BATTERY";
        case SCRSDK::CrPowerSource_PoE: return "POE";
        default: return hex(raw);
    }
}

std::string autoPowerOffTempLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrAutoPowerOffTemperature_Standard: return "STANDARD";
        case SCRSDK::CrAutoPowerOffTemperature_High: return "HIGH";
        default: return hex(raw);
    }
}

// 몇 도인지는 안 준다 — 이 세 단계가 전부다 (SDK 2.01 문서)
std::string overheatingLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrDeviceOverheatingState_NotOverheating: return "NORMAL";
        case SCRSDK::CrDeviceOverheatingState_PreOverheating: return "PRE";
        case SCRSDK::CrDeviceOverheatingState_Overheating: return "OVERHEATING";
        default: return hex(raw);
    }
}

std::string whiteBalanceLabel(uint64_t raw) {
    switch (raw) {
        case SCRSDK::CrWhiteBalance_AWB: return "AWB";
        case SCRSDK::CrWhiteBalance_Daylight: return "DAYLIGHT";
        case SCRSDK::CrWhiteBalance_ColorTemp: return "K";
        default: return hex(raw);
    }
}

}  // namespace

ShutterValue decodeShutter(uint32_t raw) {
    return ShutterValue{static_cast<uint16_t>(raw >> 16), static_cast<uint16_t>(raw & 0xFFFF), raw == 0};
}

double shutterSecondsShown(const ShutterValue& v) {
    if (v.isBulb || v.denominator == 0) {
        return 0.0;
    }
    return static_cast<double>(v.numerator) / v.denominator;
}

double shutterSecondsTrue(const ShutterValue& v) {
    const double shown = shutterSecondsShown(v);
    if (shown <= 0.0) {
        return 0.0;
    }
    // 표시값은 반올림된 옛 숫자다. 실제 노출은 1/3스톱 격자 위에 있다 (overhead_tool 실측)
    return std::pow(2.0, std::round(std::log2(shown) * kStopsPerThird) / kStopsPerThird);
}

double shutterEv(const ShutterValue& v) {
    const double seconds = shutterSecondsTrue(v);
    return seconds > 0.0 ? std::log2(seconds) : 0.0;
}

std::string shutterDisplay(const ShutterValue& v) {
    if (v.isBulb) {
        return "BULB";
    }
    const double shown = shutterSecondsShown(v);
    if (shown >= 1.0 || v.numerator > 1) {
        return trimmedDecimal(shown) + "\"";
    }
    return "1/" + std::to_string(v.denominator);
}

FNumberValue decodeFNumber(uint16_t raw) {
    const bool valid = raw != SCRSDK::CrFnumber_IrisClose && raw != SCRSDK::CrFnumber_Unknown &&
                       raw != SCRSDK::CrFnumber_Nothing && raw != 0;
    return FNumberValue{valid, valid ? raw / 100.0 : 0.0};
}

double fnumberEv(const FNumberValue& v) {
    return v.isValid ? 2.0 * std::log2(v.f) : 0.0;
}

std::string fnumberDisplay(const FNumberValue& v) {
    return v.isValid ? "f/" + trimmedDecimal(v.f) : "f/--";
}

IsoValue decodeIso(uint32_t raw) {
    const uint32_t value = raw & kIsoValueMask;
    return IsoValue{value == SCRSDK::CrISO_AUTO, value, ((raw >> 28) & 0x0F) == 0x1};
}

double isoEv(const IsoValue& v) {
    return (v.isAuto || v.iso == 0) ? 0.0 : std::log2(v.iso / kIsoBase);
}

std::string isoDisplay(const IsoValue& v) {
    return v.isAuto ? "ISO AUTO" : "ISO " + std::to_string(v.iso);
}

json decodeValue(uint32_t propertyCode, uint64_t raw) {
    json j = {{"raw", raw}};
    switch (propertyCode) {
        case SCRSDK::CrDeviceProperty_ShutterSpeed: {
            const ShutterValue v = decodeShutter(static_cast<uint32_t>(raw));
            j["display"] = shutterDisplay(v);
            j["is_bulb"] = v.isBulb;
            j["seconds_shown"] = shutterSecondsShown(v);
            j["seconds_true"] = shutterSecondsTrue(v);
            j["ev"] = shutterEv(v);
            break;
        }
        case SCRSDK::CrDeviceProperty_FNumber: {
            const FNumberValue v = decodeFNumber(static_cast<uint16_t>(raw));
            j["display"] = fnumberDisplay(v);
            j["is_valid"] = v.isValid;
            j["f"] = v.f;
            j["ev"] = fnumberEv(v);
            break;
        }
        case SCRSDK::CrDeviceProperty_IsoSensitivity: {
            const IsoValue v = decodeIso(static_cast<uint32_t>(raw));
            j["display"] = isoDisplay(v);
            j["is_auto"] = v.isAuto;
            j["is_extended"] = v.isExtended;
            j["iso"] = v.iso;
            j["ev"] = isoEv(v);
            break;
        }
        case SCRSDK::CrDeviceProperty_ExposureProgramMode: j["display"] = exposureProgramLabel(raw); break;
        case SCRSDK::CrDeviceProperty_FocusMode: j["display"] = focusModeLabel(raw); break;
        case SCRSDK::CrDeviceProperty_DriveMode:
            j["display"] = raw == SCRSDK::CrDrive_Single ? "SINGLE" : hex(raw);
            break;
        case SCRSDK::CrDeviceProperty_FileType: j["display"] = fileTypeLabel(raw); break;
        case SCRSDK::CrDeviceProperty_StillImageStoreDestination: j["display"] = storeDestinationLabel(raw); break;
        case SCRSDK::CrDeviceProperty_RAW_J_PC_Save_Image: j["display"] = rawJPcSaveLabel(raw); break;
        case SCRSDK::CrDeviceProperty_Still_Image_Trans_Size:
            j["display"] = raw == SCRSDK::CrPropertyStillImageTransSize_SmallSize ? "SMALL"
                         : raw == SCRSDK::CrPropertyStillImageTransSize_Original ? "ORIGINAL" : hex(raw);
            break;
        case SCRSDK::CrDeviceProperty_PriorityKeySettings:
            j["display"] = raw == SCRSDK::CrPriorityKey_PCRemote ? "PC"
                         : raw == SCRSDK::CrPriorityKey_CameraPosition ? "CAMERA" : hex(raw);
            break;
        case SCRSDK::CrDeviceProperty_DRO: j["display"] = droLabel(raw); break;
        case SCRSDK::CrDeviceProperty_WhiteBalance: j["display"] = whiteBalanceLabel(raw); break;
        case SCRSDK::CrDeviceProperty_MediaSLOT1_Status:
        case SCRSDK::CrDeviceProperty_MediaSLOT2_Status:
            j["display"] = raw == SCRSDK::CrSlotStatus_OK ? "OK"
                         : raw == SCRSDK::CrSlotStatus_NoCard ? "NO_CARD" : hex(raw);
            break;
        case SCRSDK::CrDeviceProperty_LongExposureNR: j["display"] = longExposureNrLabel(raw); break;
        case SCRSDK::CrDeviceProperty_ImageStabilizationSteadyShot: j["display"] = steadyShotLabel(raw); break;
        case SCRSDK::CrDeviceProperty_PowerSource: j["display"] = powerSourceLabel(raw); break;
        case SCRSDK::CrDeviceProperty_AutoPowerOffTemperature: j["display"] = autoPowerOffTempLabel(raw); break;
        case SCRSDK::CrDeviceProperty_DeviceOverheatingState: j["display"] = overheatingLabel(raw); break;
        case SCRSDK::CrDeviceProperty_BatteryRemain:
        case SCRSDK::CrDeviceProperty_MediaSLOT1_RemainingNumber:
        case SCRSDK::CrDeviceProperty_MediaSLOT2_RemainingNumber:
            j["display"] = std::to_string(raw);
            break;
        default:
            j["display"] = hex(raw);
            break;
    }
    return j;
}

std::vector<uint64_t> parseValueList(SCRSDK::CrDataType type, const uint8_t* data, uint32_t byteSize) {
    if (data == nullptr || byteSize == 0) {
        return {};
    }
    const uint32_t element = type & ~(SCRSDK::CrDataType_ArrayBit | SCRSDK::CrDataType_RangeBit |
                                      SCRSDK::CrDataType_SignBit);
    uint32_t size = 0;
    switch (element) {
        case SCRSDK::CrDataType_UInt8: size = 1; break;
        case SCRSDK::CrDataType_UInt16: size = 2; break;
        case SCRSDK::CrDataType_UInt32: size = 4; break;
        case SCRSDK::CrDataType_UInt64: size = 8; break;
        default: return {};
    }
    if (byteSize % size != 0) {
        return {};
    }
    std::vector<uint64_t> values;
    values.reserve(byteSize / size);
    for (uint32_t offset = 0; offset < byteSize; offset += size) {
        uint64_t v = 0;
        std::memcpy(&v, data + offset, size);  // 리틀엔디언 (ARM64·x86 공통)
        values.push_back(v);
    }
    return values;
}

std::string hexCode(uint32_t code) {
    char buf[16];
    std::snprintf(buf, sizeof(buf), "0x%04X", code);
    return buf;
}

bool failed(SCRSDK::CrError error) {
    return error != SCRSDK::CrError_None && error < SCRSDK::CrWarning_Unknown;
}

}  // namespace codec
}  // namespace lapsepilot
