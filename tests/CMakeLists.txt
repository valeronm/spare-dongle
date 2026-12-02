cmake_minimum_required(VERSION 3.20)
project(spare_dongle_tests C)

set(CMAKE_C_STANDARD 17)
set(CMAKE_C_STANDARD_REQUIRED ON)
add_compile_options(-Wall -Wextra -Werror)
include_directories(${CMAKE_CURRENT_SOURCE_DIR}/../src)
enable_testing()

include(../ffi/diagwire.cmake)
diagwire_build("")

function(suite name)
  add_executable(test_${name} test_${name}.c ${ARGN})
  target_link_libraries(test_${name} diagwire)
  add_test(NAME ${name} COMMAND test_${name})
endfunction()

suite(nuphy ../src/nuphy.c ../src/reports.c)
suite(reports ../src/reports.c)
suite(chanpick ../src/chanpick.c)
suite(noise ../src/noise.c)
suite(chanwatch ../src/chanwatch.c ../src/noise.c)
suite(link ../src/link.c ../src/nuphy.c ../src/pairwin.c ../src/reports.c ../src/blink.c)
suite(diagproto ../src/link.c ../src/nuphy.c ../src/pairwin.c
  ../src/unifying.c ../src/unifying_pairing.c ../src/hidchan.c ../src/hidpp.c ../src/reports.c
  ../src/chanwatch.c ../src/noise.c ../src/btlist.c ../src/btseen.c ../src/protocol.c
  ../src/receiver.c)
target_compile_definitions(test_diagproto PRIVATE
  FIXTURES_DIR="${CMAKE_CURRENT_SOURCE_DIR}/../tool/fixtures")
suite(history ../src/history.c ../src/noise.c)
target_compile_definitions(test_history PRIVATE
  FIXTURES_DIR="${CMAKE_CURRENT_SOURCE_DIR}/../tool/fixtures")
suite(unifying ../src/unifying.c ../src/unifying_pairing.c ../src/hidchan.c ../src/hidpp.c
  ../src/pairwin.c ../src/reports.c ../src/receiver.c)
suite(hidpp ../src/hidpp.c)
suite(hidchan ../src/hidchan.c ../src/hidpp.c)
suite(receiver ../src/receiver.c)
suite(protocol ../src/protocol.c)
suite(pairwin ../src/pairwin.c)
suite(hidmap ../src/hidmap.c)
target_compile_definitions(test_hidmap PRIVATE
  FIXTURES_DIR="${CMAKE_CURRENT_SOURCE_DIR}/fixtures")
suite(hidkeys ../src/hidkeys.c ../src/hidmap.c ../src/reports.c)
target_compile_definitions(test_hidkeys PRIVATE
  FIXTURES_DIR="${CMAKE_CURRENT_SOURCE_DIR}/fixtures")
suite(btpolicy ../src/btpolicy.c)
suite(btlist ../src/btlist.c)
suite(rcvtable ../src/rcvtable.c ../src/btlist.c ../src/receiver.c)
suite(btseen ../src/btseen.c)
suite(btpair ../src/btpair.c ../src/btpolicy.c ../src/btseen.c ../src/pairwin.c)
suite(hostpair ../src/hostpair.c ../src/btpolicy.c ../src/btlist.c ../src/receiver.c)
suite(bootinfo ../src/bootinfo.c)
suite(blink ../src/blink.c)
suite(radiogap ../src/radiogap.c)
suite(survey ../src/survey.c)
