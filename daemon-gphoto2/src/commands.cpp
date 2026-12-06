#include "commands.h"

#include <algorithm>
#include <chrono>
#include <optional>
#include <thread>
#include <utility>
#include <vector>

#include <nlohmann/json.hpp>

#include "exposure_codec.h"

namespace lapsepilot {

namespace {

using json = nlohmann::json;
using namespace std::chrono;

constexpr int kDefaultSetWindowMs = 3000;   // 소니판과 같다 — 컷 직후 거부 구간
constexpr auto kRetryInterval = milliseconds(100);

struct Setting {
    const char* name;                       // 서버가 쓰는 이름
    std::vector<const char*> widgets;       // gphoto2 설정 이름. 기종마다 달라 앞에서부터 찾는다
};

const std::vector<Setting>& exposureSettings() {
    static const std::vector<Setting> kSettings = {
        {"shutter_speed", {"shutterspeed", "shutterspeed2"}},
        {"f_number", {"f-number", "aperture"}},
        {"iso", {"iso", "isospeed"}},
    };
    return kSettings;
}

const Setting* findSetting(const std::string& name) {
    for (const auto& s : exposureSettings()) {
        if (name == s.name) {
            return &s;
        }
    }
    return nullptr;
}

struct Found {
    std::string widget;
    WidgetValue value;
};

std::optional<Found> readSetting(GphotoCamera& camera, const std::vector<const char*>& widgets, std::string& error) {
    for (const char* widget : widgets) {
        error.clear();
        if (auto value = camera.read(widget, error)) {
            return Found{widget, std::move(*value)};
        }
        if (error == "not_connected" || error == "busy_exposing") {
            return std::nullopt;
        }
    }
    return std::nullopt;
}

json ok(const json& request, json data = json::object()) {
    json res = {{"ok", true}, {"data", std::move(data)}};
    if (request.contains("id")) {
        res["id"] = request["id"];
    }
    return res;
}

json fail(const json& request, const std::string& message) {
    json res = {{"ok", false}, {"error", message}};
    if (request.is_object() && request.contains("id")) {
        res["id"] = request["id"];
    }
    return res;
}

json decodedOrNull(const std::string& name, const std::string& text) {
    const auto raw = gp::encode(name, text);
    return raw ? gp::decode(name, *raw) : json(nullptr);
}

// 이 바디에서 읽히는 점검 항목 (소니판 statusItems 중 gphoto2로 같은 뜻을 읽을 수 있는 것만)
json statusProperties(GphotoCamera& camera) {
    json props = json::object();
    std::string error;
    for (const auto& s : exposureSettings()) {
        const auto found = readSetting(camera, s.widgets, error);
        props[s.name] = found ? decodedOrNull(s.name, found->value.current) : json(nullptr);
    }
    const auto program = readSetting(camera, {"expprogram"}, error);
    if (program) {
        props["exposure_program_mode"] = gp::exposureProgram(program->value.current);
    }
    const auto focus = readSetting(camera, {"focusmode"}, error);
    if (focus) {
        props["focus_mode"] = gp::focusMode(focus->value.current);
    }
    const auto batteryText = readSetting(camera, {"batterylevel"}, error);
    if (batteryText) {
        if (auto b = gp::battery(batteryText->value.current)) {
            props["battery_remain"] = std::move(*b);
        }
    }
    return props;
}

json getStatus(GphotoCamera& camera, const json& request) {
    json data = {{"connection", toString(camera.state())}, {"model", camera.modelName()},
                 {"properties", json::object()}};
    if (camera.state() == ConnectionState::Connected) {
        data["properties"] = statusProperties(camera);
    }
    return ok(request, std::move(data));
}

json getCapabilities(GphotoCamera& camera, const json& request) {
    json data = json::object();
    for (const auto& s : exposureSettings()) {
        std::string error;
        const auto found = readSetting(camera, s.widgets, error);
        if (!found) {
            if (error == "not_connected" || error == "busy_exposing") {
                return fail(request, std::string(s.name) + ": " + error);
            }
            data[s.name] = nullptr;   // 이 바디에 없는 설정. 서버는 없는 항목으로 받는다
            continue;
        }
        json values = json::array();
        for (const auto& choice : found->value.choices) {
            if (const auto raw = gp::encode(s.name, choice)) {
                values.push_back(gp::decode(s.name, *raw));
            }
        }
        data[s.name] = {{"current", decodedOrNull(s.name, found->value.current)},
                        {"is_set_enabled", !found->value.readOnly},
                        {"values", std::move(values)}};
    }
    return ok(request, std::move(data));
}

json setProperty(GphotoCamera& camera, const json& request) {
    if (!request.contains("property") || !request["property"].is_string() ||
        !request.contains("value") || !request["value"].is_number_unsigned()) {
        return fail(request, "set_property requires string 'property' and unsigned 'value'");
    }
    const std::string name = request["property"].get<std::string>();
    const Setting* setting = findSetting(name);
    if (setting == nullptr) {
        return fail(request, "unknown_property: " + name);
    }
    const auto value = request["value"].get<uint64_t>();
    const bool verify = request.value("verify", false);
    const int windowMs = std::clamp(request.value("window_ms", kDefaultSetWindowMs), 0, kDefaultSetWindowMs);
    const auto started = steady_clock::now();
    const auto deadline = started + milliseconds(windowMs);

    std::string error;
    const auto found = readSetting(camera, setting->widgets, error);
    if (!found) {
        return fail(request, error);
    }
    // 서버는 raw 숫자를 보낸다 -> 같은 숫자로 풀리는 글자 칸을 찾아 그 글자를 보낸다
    const std::string* text = nullptr;
    for (const auto& choice : found->value.choices) {
        if (gp::encode(name, choice) == value) {
            text = &choice;
            break;
        }
    }
    if (text == nullptr) {
        return fail(request, "value_not_in_candidates");
    }

    json data = {{"property", name}, {"requested", gp::decode(name, value)}};
    bool accepted = gp::encode(name, found->value.current) == value;
    int tries = 0;
    std::string sdkError;
    while (!accepted) {
        ++tries;
        error.clear();
        accepted = camera.write(found->widget, *text, error);
        if (accepted || error == "not_connected" || steady_clock::now() + kRetryInterval >= deadline) {
            break;
        }
        sdkError = error;
        std::this_thread::sleep_for(kRetryInterval);
    }
    if (!accepted) {
        sdkError = error;
    }
    data["accepted"] = accepted;
    data["tries"] = tries;
    data["elapsed_ms"] = duration_cast<milliseconds>(steady_clock::now() - started).count();
    if (!sdkError.empty()) {
        data["sdk_error"] = sdkError;
    }
    if (verify) {
        // 되읽기: 소니판처럼 급하지 않은 곳(점검 화면·연결 직후)에서만 부탁한다
        // 소니 바디는 쓴 직후 읽으면 옛 값을 준다 (a7R5 실측) -> 소니판처럼 3초까지 다시 읽는다
        std::optional<uint64_t> actual;
        const auto verifyDeadline = steady_clock::now() + milliseconds(kDefaultSetWindowMs);
        while (true) {
            const auto after = readSetting(camera, {found->widget.c_str()}, error);
            actual = after ? gp::encode(name, after->value.current) : std::nullopt;
            if (!accepted || actual == value || steady_clock::now() + kRetryInterval >= verifyDeadline) {
                break;
            }
            std::this_thread::sleep_for(kRetryInterval);
        }
        data["actual"] = actual ? gp::decode(name, *actual) : json(nullptr);
        data["verified"] = accepted && actual == value;
    }
    return ok(request, std::move(data));
}

json dumpProperties(GphotoCamera& camera, const json& request) {
    std::string error;
    const auto all = camera.readAll(error);
    if (!error.empty()) {
        return fail(request, error);
    }
    json supported = json::array();
    const json props = statusProperties(camera);
    for (const auto& [name, value] : props.items()) {
        if (!value.is_null()) {
            supported.push_back(name);
        }
    }
    // 서버는 supported만 쓴다. 나머지는 사람이 볼 자료 — gphoto2 설정 이름과 지금 값 그대로
    return ok(request, {{"model", camera.modelName()}, {"supported", std::move(supported)}, {"properties", all}});
}

}  // namespace

std::string handleCommand(GphotoCamera& camera, const std::function<void()>& onShutdown,
                          const std::string& requestLine) {
    json request;
    try {
        request = json::parse(requestLine);
    } catch (const json::exception& e) {
        return fail(json(), std::string("invalid_json: ") + e.what()).dump();
    }
    if (!request.is_object()) {
        return fail(json(), "request_must_be_object").dump();
    }

    json response;
    try {
        const std::string cmd = request.value("cmd", "");
        std::string error;
        if (cmd == "get_status") {
            response = getStatus(camera, request);
        } else if (cmd == "get_capabilities") {
            response = getCapabilities(camera, request);
        } else if (cmd == "dump_properties") {
            response = dumpProperties(camera, request);
        } else if (cmd == "set_property") {
            response = setProperty(camera, request);
        } else if (cmd == "get_camera_time") {
            // 서버가 사진 EXIF 시각으로 넘어간다 (소니판도 못 읽는 기종은 이렇게 답한다)
            response = ok(request, {{"supported", false}, {"detail", "gphoto2"}});
        } else if (cmd == "set_camera_time") {
            response = fail(request, "not_supported");
        } else if (cmd == "capture") {
            response = camera.capture(error) ? ok(request) : fail(request, error);
        } else if (cmd == "reconnect") {
            response = camera.reconnect(error) ? ok(request, {{"model", camera.modelName()}}) : fail(request, error);
        } else if (cmd == "shutdown") {
            response = ok(request);
            onShutdown();
        } else {
            response = fail(request, "unknown_cmd: " + cmd);
        }
    } catch (const std::exception& e) {
        response = fail(request, std::string("internal_error: ") + e.what());
    }
    return response.dump(-1, ' ', false, json::error_handler_t::replace);
}

}  // namespace lapsepilot
