@echo off
chcp 65001 >nul
rem 윈도우 코드판: 서버와 데몬을 빌드하고, 서버를 뒤에 켠 뒤 화면을 연다. 이 창은 닫아도 된다.
rem 이미 켜져 있으면 화면만 연다. 끄는 곳은 화면의 [프로그램 끄기] 하나. 윈도우에서 아직 돌려 보지 않았다
cd /d "%~dp0" || exit /b 1
set URL=http://127.0.0.1:47811/

curl -fs -m 2 %URL%api/state 2>nul | findstr /c:"\"desktop\"" >nul && goto open
curl -s -m 2 -o nul %URL% && (
    echo 47811번을 다른 프로그램이 쓰고 있습니다. 그 프로그램을 끄고 다시 누르세요.
    goto fail
)
echo == 서버 빌드
cargo build --release || goto fail
echo == 데몬 빌드
if not exist target\daemon\CMakeCache.txt (
    cmake -S daemon -B target\daemon || goto fail
)
cmake --build target\daemon --config Release || goto fail

if not exist data mkdir data
rem 데몬을 끌 때 콘솔이 있어야 해서(Ctrl+Break) 숨기지 않고 작은 창으로 따로 띄운다
start "LapsePilot 서버" /min cmd /c "target\release\lapsepilot.exe --desktop >> data\lapsepilot.log 2>&1"
echo == 서버 켜는 중
for /l %%i in (1,1,90) do (
    curl -fs -m 2 %URL%api/state 2>nul | findstr /c:"\"desktop\"" >nul && goto open
    timeout /t 1 /nobreak >nul
)
echo 서버가 제때(90초) 안 켜졌습니다. 기록: data\lapsepilot.log
goto fail

:open
rem 주소창 없는 창. 엣지는 윈도우에 늘 있다
start "" msedge --app=%URL%
exit /b 0

:fail
echo 자세한 것은 docs/설치_방법.html
pause
exit /b 1
