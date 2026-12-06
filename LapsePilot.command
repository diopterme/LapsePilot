#!/bin/bash
# 맥 코드판: 더블클릭하면 서버를 뒤에 켜고 화면을 연다. 이 창은 닫아도 된다 (하는 일은 LapsePilot.sh)
exec "$(dirname "$0")/LapsePilot.sh"
