cmake_minimum_required(VERSION 3.20.0)

list(APPEND BOARD_ROOT ${CMAKE_CURRENT_SOURCE_DIR})
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(spare_dongle)

set(manifest ${CMAKE_CURRENT_SOURCE_DIR}/tool/Cargo.toml)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${manifest})
file(STRINGS ${manifest} version_line REGEX "^version = \"[0-9]+\\.[0-9]+\\.[0-9]+\"$" LIMIT_COUNT 1)
if(NOT version_line MATCHES "([0-9]+)\\.([0-9]+)\\.([0-9]+)")
  message(FATAL_ERROR "no version line in ${manifest}")
endif()
set_property(SOURCE src/core.c APPEND PROPERTY COMPILE_DEFINITIONS
  FIRMWARE_VERSION_MAJOR=${CMAKE_MATCH_1} FIRMWARE_VERSION_MINOR=${CMAKE_MATCH_2}
  FIRMWARE_VERSION_PATCH=${CMAKE_MATCH_3})

target_sources(app PRIVATE
  src/main.c src/core.c src/nuphy_main.c src/unifying_main.c src/radio.c src/noise.c src/usb.c
  src/indicator.c src/nuphy.c src/unifying.c src/unifying_pairing.c src/protocol.c src/reports.c src/chanpick.c
  src/link.c src/store.c src/diag.c src/history.c src/pairwin.c src/chanwatch.c
  src/ble.c src/bluetooth_main.c src/hidchan.c src/hidpp.c
  src/btpolicy.c src/btpair.c src/hostpair.c src/btlist.c src/btseen.c src/bootinfo.c src/blink.c
  src/receiver.c src/rcvtable.c src/radiogap.c src/survey.c src/boot.c src/bootcount.c)

include(ffi/diagwire.cmake)
# CONFIG_FPU is off, so the firmware uses the soft-float ABI.
diagwire_build(thumbv7em-none-eabi)
target_link_libraries(app PRIVATE diagwire)
