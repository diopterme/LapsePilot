#!/bin/sh
# 와이파이 명령 — root로 돈다. 웹 서버(lapsepilot 사용자)는 sudoers에 적힌 이 스크립트만 부를 수 있다.
# 설치가 root 소유로 둔다 (lapsepilot이 내용을 못 바꾼다). 입력은 stdin JSON (비밀번호가 ps에 안 보이게).
exec /opt/lapsepilot/bin/lapsepilot wifi "$@"
