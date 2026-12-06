// 명령 이름 -> GphotoCamera 호출. 주고받는 모양은 소니판(daemon/src/command_handler.cpp)과 같다
#ifndef LAPSEPILOT_GP_COMMANDS_H
#define LAPSEPILOT_GP_COMMANDS_H

#include <functional>
#include <string>

#include "gphoto_camera.h"

namespace lapsepilot {

// 요청 한 줄 -> 응답 한 줄. 예외를 밖으로 내보내지 않는다
std::string handleCommand(GphotoCamera& camera, const std::function<void()>& onShutdown,
                          const std::string& requestLine);

}  // namespace lapsepilot

#endif  // LAPSEPILOT_GP_COMMANDS_H
