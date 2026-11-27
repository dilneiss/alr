@echo off
cd /d "%~dp0.."
target\release\alr.exe playground --port 3000
