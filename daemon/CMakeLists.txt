cmake_minimum_required(VERSION 3.16)
project(lapsepilot_daemon CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

set(CRSDK_DIR ${CMAKE_CURRENT_SOURCE_DIR}/../vendor/crsdk)
set(COMMON_INCLUDES ${CRSDK_DIR}/include ${CMAKE_CURRENT_SOURCE_DIR}/third_party)

if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    # 라즈베리파이 같은 ARM 보드와 보통 PC(노트북)는 SDK 파일이 다르다
    if(CMAKE_SYSTEM_PROCESSOR MATCHES "aarch64|arm64")
        set(CRSDK_LIB_DIR ${CRSDK_DIR}/lib/linux-arm64)
    else()
        set(CRSDK_LIB_DIR ${CRSDK_DIR}/lib/linux-x64)
    endif()
    set(CRSDK_CORE_LIB ${CRSDK_LIB_DIR}/libCr_Core.so)
    set(CRSDK_RPATH "$ORIGIN")
    # SDK의 CrInt8은 char인데 ARM 리눅스는 char가 unsigned다 — 소니 RemoteCli도 이렇게 건다
    add_compile_options(-fsigned-char)
elseif(WIN32)
    set(CRSDK_LIB_DIR ${CRSDK_DIR}/lib/win64)
    set(CRSDK_CORE_LIB ${CRSDK_LIB_DIR}/Cr_Core.lib)
elseif(APPLE)
    set(CRSDK_LIB_DIR ${CRSDK_DIR}/lib/mac-universal)
    set(CRSDK_CORE_LIB ${CRSDK_LIB_DIR}/libCr_Core.dylib)
    set(CRSDK_RPATH "@executable_path")
endif()

# 소니 SDK는 약관상 저장소에 넣지 못한다 — 각자 받아 넣는다
if(NOT EXISTS ${CRSDK_DIR}/include/CRSDK/CameraRemote_SDK.h OR NOT EXISTS ${CRSDK_CORE_LIB})
    message(FATAL_ERROR
        "소니 카메라 SDK가 없습니다: ${CRSDK_LIB_DIR}\n"
        "1. 소니 사이트에서 Camera Remote SDK zip을 받습니다 (이 기계용)\n"
        "   https://support.d-imaging.sony.co.jp/app/sdk/en/index.html\n"
        "2. python3 vendor/import_crsdk.py <받은 zip>\n"
        "3. 빌드 폴더를 지우고 다시 cmake 합니다")
endif()

# 코덱 검사 — SDK 링크 없이 돈다
enable_testing()
add_executable(codec_tests tests/test_property_codec.cpp src/property_codec.cpp)
target_include_directories(codec_tests PRIVATE ${COMMON_INCLUDES})
add_test(NAME codec_tests COMMAND codec_tests)

add_executable(lapsepilotd
    src/main.cpp
    src/camera_controller.cpp
    src/command_handler.cpp
    src/control_server.cpp
    src/property_codec.cpp)
target_include_directories(lapsepilotd PRIVATE ${COMMON_INCLUDES})
if(WIN32)
    # SDK DLL은 UNICODE로 빌드돼 글자를 wchar_t로 주고받는다 (소니 RemoteCli도 같게 건다)
    target_compile_definitions(lapsepilotd PRIVATE UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN _WIN32_WINNT=0x0A00)
    target_link_libraries(lapsepilotd PRIVATE ${CRSDK_CORE_LIB} ws2_32)
    if(MSVC)
        target_compile_options(lapsepilotd PRIVATE /utf-8)   # 한글 주석이 든 UTF-8 소스를 한국어 윈도우가 CP949로 읽지 않게
        target_compile_options(codec_tests PRIVATE /utf-8)
    endif()
else()
    target_link_libraries(lapsepilotd PRIVATE ${CRSDK_CORE_LIB} pthread)
    set_target_properties(lapsepilotd PROPERTIES BUILD_RPATH "${CRSDK_RPATH}" INSTALL_RPATH "${CRSDK_RPATH}")
endif()

# libCr_Core가 CrAdapter/*를 실행 파일 기준 상대 경로로 찾는다 -> 라이브러리 일체를 옆에 복사
add_custom_command(TARGET lapsepilotd POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_directory ${CRSDK_LIB_DIR} $<TARGET_FILE_DIR:lapsepilotd>)
if(APPLE)
    # 맥은 Contents/Frameworks/CrAdapter 에 있어야 카메라 열거가 된다
    add_custom_command(TARGET lapsepilotd POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E copy_directory ${CRSDK_LIB_DIR}/CrAdapter
            $<TARGET_FILE_DIR:lapsepilotd>/Contents/Frameworks/CrAdapter
        COMMAND ${CMAKE_COMMAND} -E rm -rf $<TARGET_FILE_DIR:lapsepilotd>/CrAdapter)
endif()
