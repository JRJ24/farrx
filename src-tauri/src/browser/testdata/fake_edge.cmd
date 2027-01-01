@echo off
if defined FAKE_EDGE_OUT echo %*>> "%FAKE_EDGE_OUT%"
ping -n 20 127.0.0.1 >nul
