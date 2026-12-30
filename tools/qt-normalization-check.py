"""Measure synthetic tones through mpv without opening an audio device."""
import re
import subprocess
import tempfile
from pathlib import Path


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True, timeout=20).stderr


def loudness(path):
    log = run('ffmpeg', '-hide_banner', '-nostdin', '-i', path,
              '-af', 'ebur128=peak=true', '-f', 'null', '-')
    return float(re.findall(r'I:\s+(-?[\d.]+) LUFS', log)[-1])


with tempfile.TemporaryDirectory() as tmp:
    for volume, target in [(-14, -14), (12, -14), (0, -18), (0, -11)]:
        src, dest = Path(tmp)/'input.wav', Path(tmp)/'output.wav'
        run('ffmpeg', '-nostdin', '-y', '-f', 'lavfi', '-i',
            'sine=frequency=997:sample_rate=48000:duration=12',
            '-af', f'volume={volume}dB', '-ac', '2', src)
        run('mpv', '--no-config', '--load-scripts=no', '--no-video', '--ao=pcm',
            f'--ao-pcm-file={dest}', '--no-terminal',
            f'--af=@normalize:lavfi=[loudnorm=I={target}:TP=-1:LRA=20:linear=false,aresample=48000]', src)
        measured = loudness(dest)
        print(f'{loudness(src)} LUFS -> {measured} LUFS (target {target})')
        peaklog=run('ffmpeg','-hide_banner','-nostdin','-i',dest,'-af','ebur128=peak=true','-f','null','-')
        peak=float(re.findall(r'Peak:\s+(-?[\d.]+) dBFS',peaklog)[-1])
        assert peak<=-0.8,peak
        assert abs(measured-target) <= 0.6
        dest.unlink()


# Bounded RMS mode must respect its gain ceiling.
with tempfile.TemporaryDirectory() as tmp:
 for gain in [0,6,12]:
  src,dest=Path(tmp)/'input.wav',Path(tmp)/'output.wav'
  run('ffmpeg','-nostdin','-y','-f','lavfi','-i','sine=frequency=997:sample_rate=48000:duration=20','-af','volume=-30dB','-ac','2',src)
  run('mpv','--no-config','--load-scripts=no','--no-video','--ao=pcm',f'--ao-pcm-file={dest}','--no-terminal',f'--af=@normalize:lavfi=[dynaudnorm=f=250:g=15:m={10**(gain/20):.6f}:r=0.199526:p=0.891251:n=true:t=0.001,alimiter=limit=0.891251:level=0:latency=1]',src)
  change=loudness(dest)-loudness(src)
  print(gain,change)
  assert change<=gain+0.2
  dest.unlink()
