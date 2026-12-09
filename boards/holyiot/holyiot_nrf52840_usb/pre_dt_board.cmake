# The nRF52840's power, clock and BPROT blocks share an address, and so do its ACL and NVMC.
list(APPEND EXTRA_DTC_FLAGS "-Wno-unique_unit_address_if_enabled")
