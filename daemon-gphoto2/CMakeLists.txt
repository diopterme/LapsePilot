cmake_minimum_required(VERSION 3.16)
project(lapsepilot_daemon_gphoto2 CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

if(WIN32)
    # 윈도우에서 gphoto2는 USB 드라이버(Zadig)를 갈아 끼워야 해서 쓰지 않는다
    message(FATAL_ERROR "윈도우는 gphoto2판이 없습니다. 소니 SDK판(daemon/)을 빌드하세요")
endif()

find_package(PkgConfig REQUIRED)
pkg_check_modules(GPHOTO2 REQUIRED IMPORTED_TARGET libgphoto2)

# 제어 통로·JSON은 소니판 것을 그대로 쓴다 (소니 SDK와 무관한 파일만)
set(SONY_DAEMON_DIR ${CMAKE_CURRENT_SOURCE_DIR}/../daemon)
set(COMMON_INCLUDES ${SONY_DAEMON_DIR}/src ${SONY_DAEMON_DIR}/third_party)

# 값 변환 검사 — 카메라 없이 돈다
enable_testing()
add_executable(gp_codec_tests tests/test_exposure_codec.cpp src/exposure_codec.cpp)
target_include_directories(gp_codec_tests PRIVATE ${COMMON_INCLUDES})
add_test(NAME gp_codec_tests COMMAND gp_codec_tests)

add_executable(lapsepilotd-gp
    src/main.cpp
    src/gphoto_camera.cpp
    src/commands.cpp
    src/exposure_codec.cpp
    ${SONY_DAEMON_DIR}/src/control_server.cpp)
target_include_directories(lapsepilotd-gp PRIVATE ${COMMON_INCLUDES})
target_link_libraries(lapsepilotd-gp PRIVATE PkgConfig::GPHOTO2 pthread)
