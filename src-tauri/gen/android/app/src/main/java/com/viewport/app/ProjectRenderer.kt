package com.viewport.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Matrix
import android.net.Uri
import androidx.media3.common.Effect
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.OverlaySettings
import androidx.media3.common.VideoCompositorSettings
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.ChannelMixingAudioProcessor
import androidx.media3.common.audio.ChannelMixingMatrix
import androidx.media3.common.audio.SonicAudioProcessor
import androidx.media3.common.util.Size
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.AlphaScale
import androidx.media3.effect.Crop
import androidx.media3.effect.MatrixTransformation
import androidx.media3.effect.ScaleAndRotateTransformation
import androidx.media3.effect.SpeedChangeEffect
import androidx.media3.transformer.Composition
import androidx.media3.transformer.EditedMediaItem
import androidx.media3.transformer.EditedMediaItemSequence
import androidx.media3.transformer.Effects
import java.io.File
import java.io.FileOutputStream
import org.json.JSONArray
import org.json.JSONObject

/**
 * Turns a render plan (`vp_core::project::RenderPlan`, as JSON) into a Media3 composition.
 *
 * Every visual track is one sequence whose frames are already the size of the output, with
 * the clip placed in it and the rest transparent, so the compositor only lays them over
 * each other. The compositor draws the first sequence on top and takes its frame times:
 * that one is an empty picture for the whole length at the output's frame rate. Sound
 * comes from sequences of its own.
 */
@androidx.annotation.OptIn(UnstableApi::class)
class ProjectRenderer(private val context: Context, private val plan: JSONObject) {
  private val width = plan.getInt("width")
  private val height = plan.getInt("height")
  private val fps = Math.round(plan.getDouble("fps")).toInt().coerceAtLeast(1)
  private val durationUs = plan.getLong("durationUs")
  private val made = mutableListOf<File>()

  /** Per input of the compositor: times (µs) after a clip's end that still have its frames. */
  private val overrun = mutableMapOf<Int, List<LongRange>>()

  /** Pictures made for the render; delete them when it is over. */
  fun cleanUp() = made.forEach { it.delete() }

  fun composition(): Composition {
    val sequences = mutableListOf<EditedMediaItemSequence>()
    val nothing = plain(Color.TRANSPARENT)
    sequences.add(EditedMediaItemSequence.Builder(still(nothing, durationUs)).build())
    val visual = plan.getJSONArray("visual")
    for (i in visual.length() - 1 downTo 0) {
      val run = visual.getJSONArray(i).objects()
      overrun[sequences.size] = runOver(run)
      val items = run.map { if (it.isNull("input")) still(nothing, it.getLong("lenUs")) else picture(it) }
      sequences.add(EditedMediaItemSequence.Builder(items).build())
    }
    val background = Color.parseColor(plan.getString("background"))
    // Behind everything is black by itself.
    if (background != Color.BLACK) sequences.add(EditedMediaItemSequence.Builder(still(plain(background), durationUs)).build())
    for (run in plan.getJSONArray("audio").arrays()) sequences.add(sound(run))
    return Composition.Builder(sequences)
      .setHdrMode(Composition.HDR_MODE_TONE_MAP_HDR_TO_SDR_USING_OPEN_GL)
      .setVideoCompositorSettings(object : VideoCompositorSettings {
        override fun getOutputSize(inputSizes: MutableList<Size>) = Size(width, height)
        override fun getOverlaySettings(inputId: Int, presentationTimeUs: Long) = object : OverlaySettings {
          override fun getAlphaScale() = if (overrun[inputId]?.any { presentationTimeUs in it } == true) 0f else 1f
        }
      })
      .build()
  }

  /**
   * Media3 drops a clipped video's last frame or two, and the compositor shows whichever
   * frame is nearest: the gap after it would show early, as a flash. So a clip before a gap
   * takes a little more of its video, out of the gap, and those frames are made invisible.
   */
  private fun runOver(run: List<JSONObject>): List<LongRange> {
    val out = mutableListOf<LongRange>()
    for ((clip, gap) in run.zipWithNext()) {
      if (clip.isNull("input") || clip.getBoolean("image") || !gap.isNull("input")) continue
      val speed = clip.getDouble("speed")
      val extra = minOf(OVERRUN_US, (clip.getLong("spareUs") / speed).toLong(), gap.getLong("lenUs") / 2)
      if (extra <= 0) continue
      val end = clip.getLong("atUs") + clip.getLong("lenUs")
      clip.put("outUs", clip.getLong("outUs") + (extra * speed).toLong())
      gap.put("lenUs", gap.getLong("lenUs") - extra)
      out.add(end..end + extra)
    }
    return out
  }

  /** A one-colour picture as a file. */
  private fun plain(color: Int): Uri {
    val file = File.createTempFile("vpplain", ".png", context.cacheDir)
    made.add(file)
    val bitmap = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
    FileOutputStream(file).use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    return Uri.fromFile(file)
  }

  private fun imageItem(uri: Uri, lenUs: Long): MediaItem =
    MediaItem.Builder().setUri(uri).setMimeType(MimeTypes.IMAGE_PNG).setImageDurationMs((lenUs + 999) / 1000).build()

  /** A one-colour picture over the whole output for `lenUs`. */
  private fun still(uri: Uri, lenUs: Long): EditedMediaItem =
    EditedMediaItem.Builder(imageItem(uri, lenUs))
      .setDurationUs(lenUs)
      .setFrameRate(fps)
      .setEffects(Effects(emptyList(), listOf(Stretch(width, height))))
      .build()

  private fun uri(s: String): Uri = if (s.startsWith("http://")) Uri.parse(s) else Uri.fromFile(File(s))

  private fun picture(o: JSONObject): EditedMediaItem {
    val lenUs = o.getLong("lenUs")
    val effects = mutableListOf<Effect>()
    val source = uri(o.getString("input"))
    val image = o.getBoolean("image")
    val speed = o.getDouble("speed")
    if (!image && Math.abs(speed - 1.0) > 1e-6) effects.add(SpeedChangeEffect(speed.toFloat()))
    val turn = ((o.getDouble("turnDeg") % 360) + 360) % 360
    // Media3 turns counter-clockwise and grows the frame to fit the turned picture.
    if (turn > 1e-6) effects.add(ScaleAndRotateTransformation.Builder().setRotationDegrees((-turn).toFloat()).build())
    if (!o.isNull("crop")) {
      val c = o.getJSONObject("crop")
      val (x, y) = c.getDouble("x") to c.getDouble("y")
      val (w, h) = c.getDouble("w") to c.getDouble("h")
      // Normalized device coordinates: -1..1, y up.
      if (x > 0 || y > 0 || w < 1 || h < 1) {
        effects.add(Crop((x * 2 - 1).toFloat(), ((x + w) * 2 - 1).toFloat(), (1 - (y + h) * 2).toFloat(), (1 - y * 2).toFloat()))
      }
    }
    effects.add(Placement(width, height, o.getDouble("x"), o.getDouble("y"), o.getDouble("scale"), o.getDouble("rotateDeg")))
    val opacity = o.getDouble("opacity")
    if (opacity < 1) effects.add(AlphaScale(opacity.toFloat()))
    val builder = if (image) {
      EditedMediaItem.Builder(imageItem(source, lenUs)).setDurationUs(lenUs).setFrameRate(fps)
    } else {
      EditedMediaItem.Builder(clipped(source, o)).setRemoveAudio(true)
    }
    return builder.setEffects(Effects(emptyList(), effects)).build()
  }

  private fun clipped(uri: Uri, o: JSONObject): MediaItem = MediaItem.Builder()
    .setUri(uri)
    .setClippingConfiguration(
      MediaItem.ClippingConfiguration.Builder().setStartPositionUs(o.getLong("inUs")).setEndPositionUs(o.getLong("outUs")).build()
    )
    .build()

  private fun sound(run: JSONArray): EditedMediaItemSequence {
    val builder = EditedMediaItemSequence.Builder()
    for (o in run.objects()) {
      if (o.isNull("input")) {
        builder.addGap(o.getLong("lenUs"))
        continue
      }
      val processors = mutableListOf<AudioProcessor>()
      val speed = o.getDouble("speed").toFloat()
      if (Math.abs(speed - 1f) > 1e-6) processors.add(SonicAudioProcessor().apply { setSpeed(speed) })
      val volume = o.getDouble("volume").toFloat()
      processors.add(ChannelMixingAudioProcessor().apply {
        for (channels in 1..2) putChannelMixingMatrix(ChannelMixingMatrix.create(channels, 2).scaleBy(volume))
        // Surround sound is mixed down before it gets here on most devices; keep it if not.
        for (channels in 3..8) putChannelMixingMatrix(ChannelMixingMatrix(channels, 2, FloatArray(channels * 2) { volume / channels }))
      })
      builder.addItem(EditedMediaItem.Builder(clipped(uri(o.getString("input")), o)).setRemoveVideo(true).setEffects(Effects(processors, emptyList())).build())
    }
    return builder.build()
  }

  private companion object {
    const val OVERRUN_US = 100_000L
  }

  private fun JSONArray.objects(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }
  private fun JSONArray.arrays(): List<JSONArray> = (0 until length()).map { getJSONArray(it) }

  /** Fills the output whatever the picture's shape. */
  private class Stretch(private val w: Int, private val h: Int) : MatrixTransformation {
    override fun configure(inputWidth: Int, inputHeight: Int) = Size(w, h)
    override fun getMatrix(presentationTimeUs: Long) = Matrix()
  }

  /** Puts a picture into the output frame: fitted, times `scale`, turned clockwise about its
   *  centre, which goes to (`x`, `y`) in fractions of the frame. */
  private class Placement(
    private val w: Int,
    private val h: Int,
    private val x: Double,
    private val y: Double,
    private val scale: Double,
    private val deg: Double,
  ) : MatrixTransformation {
    private val matrix = Matrix()

    override fun configure(inputWidth: Int, inputHeight: Int): Size {
      val k = minOf(w.toDouble() / inputWidth, h.toDouble() / inputHeight) * scale
      matrix.reset()
      // From normalized coordinates to pixels about the centre (y up), and back.
      matrix.postScale((inputWidth * k / 2).toFloat(), (inputHeight * k / 2).toFloat())
      matrix.postRotate((-deg).toFloat())
      matrix.postTranslate(((x - 0.5) * w).toFloat(), ((0.5 - y) * h).toFloat())
      matrix.postScale(2f / w, 2f / h)
      return Size(w, h)
    }

    override fun getMatrix(presentationTimeUs: Long) = matrix
  }
}
