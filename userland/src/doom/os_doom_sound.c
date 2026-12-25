#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "deh_str.h"
#include "doomgeneric.h"
#include "i_sound.h"
#include "w_wad.h"
#include "z_zone.h"

#define DOOM_AUDIO_RATE 48000
#define DOOM_AUDIO_FRAMES 1024
#define DOOM_SOUND_CHANNELS 16
#define DOOM_DMX_HEADER_BYTES 8
#define DOOM_DMX_HEADER_SIZE 24
#define DOOM_DMX_TRAILER_SIZE 16
#define DOOM_DMX_MIN_SAMPLES 48
#define DOOM_AUDIO_ERROR_NO_SPACE (-28)

extern int64_t os_doom_audio_open(void);
extern int64_t os_doom_audio_write(uint64_t handle, const uint8_t *buffer, size_t length);
extern int64_t os_doom_audio_close(uint64_t handle);

typedef struct
{
    uint8_t *samples;
    uint32_t sample_count;
    uint32_t sample_index;
    uint32_t sample_rate;
    uint64_t phase;
    int volume;
    int separation;
    boolean active;
} doom_sound_channel_t;

static snddevice_t sound_devices[] = {SNDDEVICE_SB};
static doom_sound_channel_t channels[DOOM_SOUND_CHANNELS];
static int16_t output[DOOM_AUDIO_FRAMES * 2];
static uint64_t audio_handle;
static uint32_t last_update_ms;
static uint32_t pending_frames;
static uint64_t sample_remainder;
static boolean sound_initialized;
static boolean sound_error_reported;
static boolean first_sound_reported;
static boolean use_sfx_prefix;

int use_libsamplerate = 0;
float libsamplerate_scale = 0.65f;

static boolean FlushOutput(void);

static void StopChannel(int channel)
{
    doom_sound_channel_t *sound;

    if (channel < 0 || channel >= DOOM_SOUND_CHANNELS)
    {
        return;
    }

    sound = &channels[channel];
    free(sound->samples);
    memset(sound, 0, sizeof(*sound));
}

static int GetSfxLumpNum(sfxinfo_t *sfxinfo)
{
    char name[9];
    const char *sound_name;
    size_t position = 0;
    size_t index = 0;

    if (sfxinfo->link != NULL)
    {
        sfxinfo = sfxinfo->link;
    }
    sound_name = DEH_String(sfxinfo->name);
    if (use_sfx_prefix)
    {
        name[position++] = 'd';
        name[position++] = 's';
    }
    while (position < sizeof(name) - 1 && sound_name[index] != '\0')
    {
        name[position++] = sound_name[index++];
    }
    name[position] = '\0';
    return W_GetNumForName(name);
}

static boolean InitSound(boolean sfx_prefix)
{
    int64_t result = os_doom_audio_open();
    if (result <= 0)
    {
        printf("Doom sound: audio device unavailable (%d)\n", (int)result);
        return false;
    }

    memset(channels, 0, sizeof(channels));
    audio_handle = (uint64_t)result;
    last_update_ms = DG_GetTicksMs();
    pending_frames = 0;
    sample_remainder = 0;
    sound_error_reported = false;
    first_sound_reported = false;
    use_sfx_prefix = sfx_prefix;
    sound_initialized = true;
    printf("Doom sound: 48 kHz effects output enabled\n");
    return true;
}

static void ShutdownSound(void)
{
    int channel;

    if (!sound_initialized)
    {
        return;
    }
    for (channel = 0; channel < DOOM_SOUND_CHANNELS; ++channel)
    {
        StopChannel(channel);
    }
    os_doom_audio_close(audio_handle);
    audio_handle = 0;
    sound_initialized = false;
}

static void UpdateSoundParams(int channel, int volume, int separation)
{
    if (channel < 0 || channel >= DOOM_SOUND_CHANNELS)
    {
        return;
    }
    if (volume < 0) volume = 0;
    if (volume > 127) volume = 127;
    if (separation < 0) separation = 0;
    if (separation > 254) separation = 254;
    channels[channel].volume = volume;
    channels[channel].separation = separation;
}

static int StartSound(sfxinfo_t *sfxinfo, int channel, int volume, int separation)
{
    unsigned int lump_length;
    unsigned int sample_count;
    unsigned int sample_rate;
    int lump_number;
    uint8_t *lump_data;
    uint8_t *samples;
    doom_sound_channel_t *sound;

    if (!sound_initialized || channel < 0 || channel >= DOOM_SOUND_CHANNELS)
    {
        return -1;
    }

    StopChannel(channel);
    lump_number = sfxinfo->lumpnum;
    if (lump_number < 0)
    {
        return -1;
    }
    lump_length = (unsigned int)W_LumpLength((unsigned int)lump_number);
    if (lump_length < DOOM_DMX_HEADER_BYTES)
    {
        return -1;
    }

    lump_data = W_CacheLumpNum(lump_number, PU_STATIC);
    if (lump_data == NULL ||
        lump_data[0] != 3 || lump_data[1] != 0)
    {
        W_ReleaseLumpNum(lump_number);
        return -1;
    }
    sample_rate = (unsigned int)lump_data[2] | ((unsigned int)lump_data[3] << 8);
    sample_count = (unsigned int)lump_data[4]
        | ((unsigned int)lump_data[5] << 8)
        | ((unsigned int)lump_data[6] << 16)
        | ((unsigned int)lump_data[7] << 24);
    if (sample_count <= DOOM_DMX_MIN_SAMPLES ||
        sample_count > lump_length - DOOM_DMX_HEADER_BYTES ||
        sample_rate < 4000 || sample_rate > DOOM_AUDIO_RATE)
    {
        W_ReleaseLumpNum(lump_number);
        return -1;
    }

    sample_count -= DOOM_DMX_TRAILER_SIZE * 2;
    samples = malloc(sample_count);
    if (samples == NULL)
    {
        W_ReleaseLumpNum(lump_number);
        return -1;
    }
    memcpy(samples, lump_data + DOOM_DMX_HEADER_SIZE, sample_count);
    W_ReleaseLumpNum(lump_number);

    sound = &channels[channel];
    sound->samples = samples;
    sound->sample_count = sample_count;
    sound->sample_rate = sample_rate;
    sound->volume = volume;
    sound->separation = separation;
    sound->active = true;
    if (!first_sound_reported)
    {
        printf("Doom sound: first sound effect started\n");
        first_sound_reported = true;
    }
    return channel;
}

static void Update(void)
{
    uint32_t now;
    uint32_t elapsed_ms;
    uint64_t scaled_frames;
    uint64_t frames_to_mix;

    if (!sound_initialized)
    {
        return;
    }
    if (!FlushOutput())
    {
        return;
    }

    now = DG_GetTicksMs();
    elapsed_ms = now - last_update_ms;
    last_update_ms = now;
    scaled_frames = (uint64_t)elapsed_ms * DOOM_AUDIO_RATE + sample_remainder;
    frames_to_mix = scaled_frames / 1000;
    sample_remainder = scaled_frames % 1000;
    if (frames_to_mix > DOOM_AUDIO_FRAMES * 4)
    {
        frames_to_mix = DOOM_AUDIO_FRAMES * 4;
    }

    while (frames_to_mix != 0)
    {
        int32_t left = 0;
        int32_t right = 0;
        int channel;

        for (channel = 0; channel < DOOM_SOUND_CHANNELS; ++channel)
        {
            doom_sound_channel_t *sound = &channels[channel];
            int32_t sample;
            int32_t left_pan;
            int32_t right_pan;
            if (!sound->active)
            {
                continue;
            }

            sample = ((int32_t)sound->samples[sound->sample_index] - 128) * 256;
            left_pan = 254 - sound->separation;
            right_pan = sound->separation;
            left += sample * sound->volume * left_pan / (127 * 254);
            right += sample * sound->volume * right_pan / (127 * 254);

            sound->phase += sound->sample_rate;
            while (sound->phase >= DOOM_AUDIO_RATE && sound->active)
            {
                sound->phase -= DOOM_AUDIO_RATE;
                ++sound->sample_index;
                if (sound->sample_index >= sound->sample_count)
                {
                    StopChannel(channel);
                }
            }
        }

        if (left > INT16_MAX) left = INT16_MAX;
        if (left < INT16_MIN) left = INT16_MIN;
        if (right > INT16_MAX) right = INT16_MAX;
        if (right < INT16_MIN) right = INT16_MIN;
        output[pending_frames * 2] = (int16_t)left;
        output[pending_frames * 2 + 1] = (int16_t)right;
        ++pending_frames;
        --frames_to_mix;

        if (pending_frames == DOOM_AUDIO_FRAMES)
        {
            if (!FlushOutput())
            {
                return;
            }
        }
    }
}

static boolean SoundIsPlaying(int channel)
{
    return channel >= 0
        && channel < DOOM_SOUND_CHANNELS
        && channels[channel].active;
}

static void CacheSounds(sfxinfo_t *sounds, int num_sounds)
{
    (void)sounds;
    (void)num_sounds;
}

static boolean FlushOutput(void)
{
    int64_t result;

    if (pending_frames != DOOM_AUDIO_FRAMES)
    {
        return true;
    }

    result = os_doom_audio_write(
        audio_handle,
        (const uint8_t *)output,
        sizeof(output));
    if (result == (int64_t)sizeof(output))
    {
        pending_frames = 0;
        return true;
    }
    if (result == DOOM_AUDIO_ERROR_NO_SPACE)
    {
        return false;
    }
    if (!sound_error_reported)
    {
        printf("Doom sound: PCM write failed (%d)\n", (int)result);
        sound_error_reported = true;
    }
    os_doom_audio_close(audio_handle);
    sound_initialized = false;
    return false;
}

sound_module_t DG_sound_module =
{
    sound_devices,
    sizeof(sound_devices) / sizeof(sound_devices[0]),
    InitSound,
    ShutdownSound,
    GetSfxLumpNum,
    Update,
    UpdateSoundParams,
    StartSound,
    StopChannel,
    SoundIsPlaying,
    CacheSounds
};

static boolean InitMusic(void)
{
    return false;
}

static void ShutdownMusic(void) {}
static void SetMusicVolume(int volume) { (void)volume; }
static void PauseMusic(void) {}
static void ResumeMusic(void) {}
static void *RegisterSong(void *data, int length) { (void)data; (void)length; return NULL; }
static void UnregisterSong(void *handle) { (void)handle; }
static void PlaySong(void *handle, boolean looping) { (void)handle; (void)looping; }
static void StopSong(void) {}
static boolean MusicIsPlaying(void) { return false; }

music_module_t DG_music_module =
{
    sound_devices,
    sizeof(sound_devices) / sizeof(sound_devices[0]),
    InitMusic,
    ShutdownMusic,
    SetMusicVolume,
    PauseMusic,
    ResumeMusic,
    RegisterSong,
    UnregisterSong,
    PlaySong,
    StopSong,
    MusicIsPlaying,
    NULL
};
