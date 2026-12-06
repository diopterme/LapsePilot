// SDK 글자(CrChar)와 std::string 사이. 윈도우 SDK는 UNICODE로 빌드돼 wchar_t를 쓰고, 맥·리눅스는 char다.
// 윈도우에서 들어오는 글자(명령줄 인자, 임시 폴더 경로)는 시스템 코드페이지고, 나가는 JSON은 UTF-8이어야 한다.
#ifndef LAPSEPILOT_NATIVE_TEXT_H
#define LAPSEPILOT_NATIVE_TEXT_H

#include <string>

#include "CRSDK/CrTypes.h"

#ifdef _WIN32
#include <windows.h>
#endif

namespace lapsepilot {

using NativeString = std::basic_string<CrChar>;

#ifdef _WIN32
inline NativeString toNative(const std::string& text) {
    if (text.empty()) {
        return {};
    }
    const int n = ::MultiByteToWideChar(CP_ACP, 0, text.data(), static_cast<int>(text.size()), nullptr, 0);
    NativeString out(static_cast<size_t>(n), L'\0');
    ::MultiByteToWideChar(CP_ACP, 0, text.data(), static_cast<int>(text.size()), out.data(), n);
    return out;
}

inline std::string toUtf8(const CrChar* text) {
    if (text == nullptr || *text == L'\0') {
        return {};
    }
    const int n = ::WideCharToMultiByte(CP_UTF8, 0, text, -1, nullptr, 0, nullptr, nullptr);
    std::string out(static_cast<size_t>(n), '\0');
    ::WideCharToMultiByte(CP_UTF8, 0, text, -1, out.data(), n, nullptr, nullptr);
    out.resize(static_cast<size_t>(n) - 1);  // 끝의 널 문자
    return out;
}
#else
inline NativeString toNative(const std::string& text) { return text; }
inline std::string toUtf8(const CrChar* text) { return text != nullptr ? text : ""; }
#endif

}  // namespace lapsepilot

#endif  // LAPSEPILOT_NATIVE_TEXT_H
