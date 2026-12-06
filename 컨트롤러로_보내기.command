#!/bin/bash
# 맥: 더블클릭하면 이 코드를 컨트롤러로 보내고 설치까지 한다 (tools/send.sh). 끝나면 화면이 열린다
cd "$(dirname "$0")" || exit 1
./tools/send.sh
read -r -p "엔터를 누르면 닫힙니다"
