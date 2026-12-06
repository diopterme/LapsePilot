// 명령 이름 -> CameraController 호출 (계획 5장 명령 표)
#ifndef LAPSEPILOT_COMMAND_HANDLER_H
#define LAPSEPILOT_COMMAND_HANDLER_H

#include <functional>
#include <string>

#include "camera_controller.h"

namespace lapsepilot {

class CommandHandler {
public:
    CommandHandler(CameraController& camera, std::function<void()> onShutdown);

    // 요청 한 줄 -> 응답 한 줄. 예외를 밖으로 내보내지 않는다
    std::string handle(const std::string& requestLine);

private:
    CameraController& camera_;
    const std::function<void()> onShutdown_;
};

}  // namespace lapsepilot

#endif  // LAPSEPILOT_COMMAND_HANDLER_H
