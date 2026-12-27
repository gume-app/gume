// The engine's C functions, for Swift. See ../src/lib.rs for what each does,
// and apps/android/PROTOCOL.md for the JSON commands.
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/// Give back with gume_free. `data` is null when there is nothing.
typedef struct {
    uint8_t *data;
    size_t length;
} GumeBytes;

void gume_free(GumeBytes bytes);
void gume_init(const char *data_dir, const char *version);

void *gume_create(void);
void gume_destroy(void *edit);
GumeBytes gume_command(const void *edit, const char *command);
/// Width and height (little-endian u32s), then RGBA. With `soon` a finger that
/// goes back gets the nearest picture there is, until gume_settle_frame says.
GumeBytes gume_render_frame(const void *edit, double time, uint32_t max_width, uint32_t max_height, bool playing,
                            bool soon);
/// A few milliseconds of work on what may be asked for next: 0 when there is
/// none left, 1 when there is, 2 when the last picture is to be drawn again.
int32_t gume_settle_frame(const void *edit);
GumeBytes gume_thumbnail(const void *edit, uint64_t media, uint32_t width, uint32_t height);
GumeBytes gume_sample(const char *list, const char *value, const uint8_t *from, size_t from_length, const uint8_t *to,
                      size_t to_length);
/// Floats: 50 peaks a second.
GumeBytes gume_waveform(const void *edit, uint64_t media);
GumeBytes gume_text_picture(const char *request, uint32_t width, uint32_t height);

void *gume_filmstrip_start(const void *edit, uint64_t media, uint32_t height, double *step);
/// The picture's place (little-endian u32), then as gume_render_frame.
GumeBytes gume_filmstrip_next(const void *strip);
void gume_filmstrip_stop(void *strip);

void *gume_audio_start(const void *edit, double time, uint32_t rate);
/// Stereo floats.
GumeBytes gume_audio_next(void *audio);
void gume_audio_stop(void *audio);

void *gume_record_start(uint32_t rate, uint16_t channels);
bool gume_record_write(void *recording, const float *samples, size_t count);
/// The path of what was recorded.
GumeBytes gume_record_stop(void *recording, bool keep);
