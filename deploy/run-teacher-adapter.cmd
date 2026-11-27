@echo off
cd /d "%~dp0.."
target\release\alr.exe teacher-adapter --port 5273
