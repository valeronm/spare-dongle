"""Writes nordic-dfu-frames.hex: the init packet nrfutil builds for a 9000-byte application, then
every frame its serial client sends to upload it to Nordic's USB DFU bootloader.

Run from tool/fixtures with a Python that has nrfutil 6.1.7 installed, its BLE driver aside:
PROTOCOL_BUFFERS_PYTHON_IMPLEMENTATION=python python make_nordic_dfu_frames.py
"""

import binascii
import os
import struct
import sys
import tempfile
import types
import zipfile

# The serial client imports the BLE driver only for its exception type, and the device lister and
# DFU trigger only to find a board; none of them is used here.
exceptions = types.ModuleType("pc_ble_driver_py.exceptions")
exceptions.NordicSemiException = type("NordicSemiException", (Exception,), {})
sys.modules["pc_ble_driver_py"] = types.ModuleType("pc_ble_driver_py")
sys.modules["pc_ble_driver_py.exceptions"] = exceptions
for name, attr in [
    ("nordicsemi.lister.device_lister", "DeviceLister"),
    ("nordicsemi.dfu.dfu_trigger", "DFUTrigger"),
]:
    module = types.ModuleType(name)
    setattr(module, attr, object)
    sys.modules[name] = module

from nordicsemi.dfu.dfu_transport_serial import DFUAdapter, DfuTransportSerial, Slip
from nordicsemi.dfu.package import Package

# SLIP_MTU in the SDK's nrf_dfu_serial_usb.c, for its 1024-byte receive buffer.
MTU = 2 * (1024 + 1) + 1
# INIT_COMMAND_MAX_SIZE in nrf_dfu_types.h, and the flash page a data object fills.
COMMAND_MAX = 512
DATA_MAX = 4096

image = bytes((i * 7 + 3) & 0xFF for i in range(9000))


def init_packet():
    """What `nrfutil pkg generate --hw-version 52 --sd-req 0x00 --application-version 0
    --app-boot-validation VALIDATE_GENERATED_CRC --application app.bin` puts in the package's .dat
    file. The command passes --sd-req as both sd_req and sd_id, and only sd_id reaches the
    application's init packet."""
    with tempfile.TemporaryDirectory() as work:
        app = os.path.join(work, "app.bin")
        with open(app, "wb") as f:
            f.write(image)
        package = Package(
            debug_mode=False,
            hw_version=52,
            app_version=0,
            bl_version=None,
            sd_req=[0x00],
            sd_id=[0x00],
            app_fw=app,
            app_boot_validation="VALIDATE_GENERATED_CRC",
        )
        zip_path = os.path.join(work, "app.zip")
        package.generate_package(zip_path)
        with zipfile.ZipFile(zip_path) as z:
            return z.read("app.dat")


class FakeBootloader:
    """Answers each request the way the bootloader does when everything succeeds, and keeps
    every frame written to it."""

    def __init__(self):
        self.frames = []
        self.replies = bytearray()
        self.object = b""

    def write(self, packet):
        self.frames.append(bytes(packet))
        decoded = []
        state = Slip.SLIP_STATE_DECODING
        for b in packet:
            done, state, decoded = Slip.decode_add_byte(b, decoded, state)
        request = bytes(decoded)
        op, body = request[0], request[1:]
        reply = None
        if op == 0x09:
            reply = body[:1]
        elif op in (0x01, 0x02, 0x04):
            reply = b""
        elif op == 0x07:
            reply = struct.pack("<H", MTU)
        elif op == 0x06:
            self.object = b""
            max_size = COMMAND_MAX if body[0] == 1 else DATA_MAX
            reply = struct.pack("<III", max_size, 0, 0)
        elif op == 0x08:
            self.object += body
        elif op == 0x03:
            crc = binascii.crc32(self.object) & 0xFFFFFFFF
            reply = struct.pack("<II", len(self.object), crc)
        if reply is not None:
            self.replies += bytes(Slip.encode([0x60, op, 0x01] + list(reply)))

    def read(self, n):
        out, self.replies = bytes(self.replies[:n]), self.replies[n:]
        return out


init = init_packet()
port = FakeBootloader()
transport = DfuTransportSerial(com_port=None)
transport.serial_port = port
transport.dfu_adapter = DFUAdapter(port)
transport._DfuTransportSerial__ping()
transport._DfuTransportSerial__set_prn()
transport._DfuTransportSerial__get_mtu()
transport.send_init_packet(init)
transport.send_firmware(image)
assert port.object == image, "the fake bootloader did not receive the whole image"

with open("nordic-dfu-frames.hex", "w") as out:
    for line in [init] + port.frames:
        out.write(" ".join(f"{b:02x}" for b in line) + "\n")
