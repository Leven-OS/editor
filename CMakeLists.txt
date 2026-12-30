# SPDX-FileCopyrightText: 2026 Project authors
# SPDX-License-Identifier: GPL-3.0-or-later
cmake_minimum_required(VERSION 3.24)
project(editor VERSION 26.12.8 LANGUAGES C CXX)
if(PROJECT_IS_TOP_LEVEL)
    set(PLATFORM_CASTI "")
    include(cmake/parts.cmake)
    parts(platform design)
    enable_testing()
endif()

# SPDX-FileCopyrightText: 2026 Leven OS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
apps(editor EditorApp
    FILES src/main.cpp src/background.h src/card.cpp src/card.h src/editor.cpp src/editor.h src/canvas.cpp src/canvas.h src/canvas-input.cpp src/accessibility.cpp
    QML qml/Main.qml qml/Tabs.qml qml/Searching.qml qml/ToLine.qml qml/Toggle.qml
    LIBRARIES )
# The core reports an invalid regex and locked backups by exception
kde_target_enable_exceptions(leven-editor PRIVATE)
