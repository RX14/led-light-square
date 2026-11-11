module RP2040::Bootrom
  def self.check_rom
    if Pointer(Char).new(0x10).load != 'M' ||
       Pointer(Char).new(0x11).load != 'u' ||
       Pointer(Char).new(0x12).load != 0x01
      panic("Unknown or invalid bootrom")
    end
  end

  alias Lookup = (UInt16*, UInt32) -> Void*

  private def self.rom_pointer(rom_addr : UInt64) : Void*
    addr = Pointer(UInt16).new(rom_addr).load
    Pointer(Void).new(addr)
  end

  def self.lookup_func_addr(c1 : Char, c2 : Char) : Void*
    lookup_fn = Lookup.new(rom_pointer(0x18))
    code = c2.codepoint << 8 | c1.codepoint

    lookup_fn.call(rom_pointer(0x14), code)
  end
end
