module RP2040::CrystalOscillator
  @@frequency : Frequency?

  def self.frequency : Frequency
    @@frequency || panic("Oscillator not yet initialised")
  end

  def self.configure(crystal_frequency : Frequency)
    XOSC::CTRL.set(enable: :enable, freq_range: :val_1_15MHZ)
    until XOSC::STATUS.stable
    end

    @@frequency = crystal_frequency
  end
end
