# TODO: become class
module Code4b5b
  @@lookup_table = begin
    table = uninitialized UInt8[16]

    table[0] = 0b11110
    table[1] = 0b01001
    table[2] = 0b10100
    table[3] = 0b10101
    table[4] = 0b01010
    table[5] = 0b01011
    table[6] = 0b01110
    table[7] = 0b01111
    table[8] = 0b10010
    table[9] = 0b10011
    table[10] = 0b10110
    table[11] = 0b10111
    table[12] = 0b11010
    table[13] = 0b11011
    table[14] = 0b11100
    table[15] = 0b11101

    table
  end

  def self.init
  end

  def self.tick
  end
end
