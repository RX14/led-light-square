struct Frequency
  def initialize(*, @hertz : Int32)
  end

  def self.new(*, khz : Int32)
    new(hertz: 1000 * khz)
  end

  def self.new(*, mhz : Int32)
    new(hertz: 1_000_000 * mhz)
  end

  def hz : Int32
    @hertz
  end
end
