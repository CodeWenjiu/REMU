package nzea_bench

import nzea_rtl.Elaborate
import nzea_rtl.stat.StatRegion

/** What every bench object shares: the scope and region its cycle counter is declared in — above the design, so a
  * foreign core reports the same number as the tile — and the pass-through elaboration.
  *
  * The object's own parameter is written to the config file as it stands. The harness never spells a design's knobs as
  * flags of its own: a flag surface here would be a second place where, say, a cache's geometry is stated, and every
  * object would have to grow a field for every knob its design later gains.
  */
object Bench:
    val Source = "bench"
    val Region = StatRegion("bench", "Benchmark harness")

    def withLinked[T, P: upickle.default.Writer](parameter: P, moduleName: String)(
        main: Array[String] => Unit
    )(lower: os.Path => T): T =
        val scratch = os.temp.dir(prefix = "nzea-bench")
        try
            Elaborate.withLinked(
                moduleName,
                scratch,
                configFile => os.write.over(configFile, upickle.default.write(parameter)),
                configFile => main(Array("design", configFile.toString))
            )(lower)
        finally os.remove.all(scratch)
