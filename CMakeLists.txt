cmake_minimum_required(VERSION 3.20.0)

list(APPEND BOARD_ROOT ${CMAKE_CURRENT_SOURCE_DIR})
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(spare_dongle)

# Zephyr maps these out of __FILE__ but leaves them in the debug info, so the ELF would depend on
# where it was built.
# Where several match, the last wins, and the build folder may sit inside the source.
zephyr_compile_options(
  -ffile-prefix-map=${ZEPHYR_SDK_INSTALL_DIR}=ZEPHYR_SDK
  -ffile-prefix-map=${WEST_TOPDIR}=WEST_TOPDIR
  -ffile-prefix-map=${CMAKE_SOURCE_DIR}=CMAKE_SOURCE_DIR
  -ffile-prefix-map=${CMAKE_BINARY_DIR}=CMAKE_BINARY_DIR)

# A build to compare with a published release's file has to carry that release's version and commit.
if(STAMP_VERSION)
  set(version ${STAMP_VERSION})
else()
  set(version_file ${CMAKE_CURRENT_SOURCE_DIR}/FIRMWARE_VERSION)
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${version_file})
  file(STRINGS ${version_file} version LIMIT_COUNT 1)
endif()
if(NOT version MATCHES "^([0-9]+)\\.([0-9]+)\\.([0-9]+)$")
  message(FATAL_ERROR "the firmware's version is '${version}', not three numbers")
endif()
set_property(SOURCE src/core.c APPEND PROPERTY COMPILE_DEFINITIONS
  FIRMWARE_VERSION_MAJOR=${CMAKE_MATCH_1} FIRMWARE_VERSION_MINOR=${CMAKE_MATCH_2}
  FIRMWARE_VERSION_PATCH=${CMAKE_MATCH_3})

include(cmake/portable_sources.cmake)
target_sources(app PRIVATE
  src/main.c src/core.c src/nuphy_main.c src/unifying_main.c src/bluetooth_main.c
  src/radio.c src/ble.c src/usb.c src/indicator.c src/store.c src/elsewhere.c src/diag.c src/boot.c
  ${SPARE_DONGLE_PORTABLE_SOURCES})

# Runs on every build because the dirty flag follows edits that leave .git untouched.
set(build_commit ${CMAKE_CURRENT_BINARY_DIR}/build_commit/build_commit.h)
add_custom_target(build_commit
  COMMAND ${CMAKE_COMMAND} -Dsource=${CMAKE_CURRENT_SOURCE_DIR} -Dout=${build_commit}
    -Dstamp=${STAMP_COMMIT}
    -P ${CMAKE_CURRENT_SOURCE_DIR}/cmake/build_commit.cmake
  BYPRODUCTS ${build_commit})
add_dependencies(app build_commit)
target_include_directories(app PRIVATE ${CMAKE_CURRENT_BINARY_DIR}/build_commit)

# Zephyr links with --build-id=none; a later option wins.
zephyr_ld_options(-Wl,--build-id=sha1)
zephyr_linker_sources(RODATA src/build_id.ld)
# The compiler may fold every read of image_ident, and --gc-sections would then drop it.
zephyr_linker_sources(RODATA src/image_ident.ld)

include(ffi/diagwire.cmake)
# CONFIG_FPU is off, so the firmware uses the soft-float ABI.
diagwire_build(thumbv7em-none-eabi)
target_link_libraries(app PRIVATE diagwire)
