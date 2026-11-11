struct Serial4B5B
  # Data to be sent/received
  @data = Slice(UInt8).empty
  # State machine
  @state = State::Idle
  # Counter used within each state
  @counter = 0u8

  enum State : UInt8
    Idle
    Send
  end

  def send(data : Slice(UInt8)) : Nil
    panic("Send still in progress") unless @state.idle?
    @data = data
    @state = State::Send
  end

  def tick(gpio)
    case @state
    in .idle?
      # Nothing
    in .send?
      output = gpio.output!

      if 0 <= @counter < 5
        nibble = @data[0] & 0b1111
      elsif 5 <= @counter < 10
        nibble = (@data[0] >> 4) & 0b1111
      end

      send_symbol(Symbol.from_nibble(nibble), output)

      if @counter == 9
        @data += 1
        @counter = 0
      else
        @counter += 1
      end

      @state = State::Idle if @data.empty?
    end
  end

  def send_symbol(symbol : Symbol, output)
    encoding = symbol.encoding

    case @counter % 5
    when 0
      output.high = encoding.bits_set?(0b10000)
    when 1
      output.high = encoding.bits_set?(0b01000)
    when 2
      output.high = encoding.bits_set?(0b00100)
    when 3
      output.high = encoding.bits_set?(0b00010)
    when 4
      output.high = encoding.bits_set?(0b00001)
    end
  end

  enum Symbol : UInt8
    D0
    D1
    D2
    D3
    D4
    D5
    D6
    D7
    D8
    D9
    DA
    DB
    DC
    DD
    DE
    DF
    Halt
    Idle
    Start1
    Start2
    Start3
    Quiet
    Reset
    Set
    End

    def self.from_nibble(nibble : UInt8)
      case nibble
      when 0
        D0
      when 1
        D1
      when 2
        D2
      when 3
        D3
      when 4
        D4
      when 5
        D5
      when 6
        D6
      when 7
        D7
      when 8
        D8
      when 9
        D9
      when 10
        DA
      when 11
        DB
      when 12
        DC
      when 13
        DD
      when 14
        DE
      when 15
        DF
      else
        panic("More than 4 bits passed to Symbol.from_nibble")
      end
    end

    def encoding : UInt8
      case self
      in D0
        0b11110
      in D1
        0b01001
      in D2
        0b10100
      in D3
        0b10101
      in D4
        0b01010
      in D5
        0b01011
      in D6
        0b01110
      in D7
        0b01111
      in D8
        0b10010
      in D9
        0b10011
      in DA
        0b10110
      in DB
        0b10111
      in DC
        0b11010
      in DD
        0b11011
      in DE
        0b11100
      in DF
        0b11101
      in Halt
        0b00100
      in Idle
        0b11111
      in Start1
        0b11000
      in Start2
        0b10001
      in Start3
        0b00110
      in Quiet
        0b00000
      in Rest
        0b00111
      in Set
        0b11001
      in End
        0b01101
      end
    end
  end
end
