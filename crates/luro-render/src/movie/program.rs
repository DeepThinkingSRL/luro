//! Multi-shot program rendering: storyboard previews and MP4 export of an assembled
//! [`Program`], with crossfades and dips composited in 8-bit display space. Audio is only
//! an existing user-provided WAV muxed by FFmpeg; nothing is synthesised.
use super::{frames, validate_output, Framing, VideoFormat, VideoOutput};
use luro_core::production::Program;
use luro_core::SceneDocument;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Per local frame of one segment: black-fade gain, incoming crossfade weight (when
/// blended with the previous shot) and the first frame kept for the next crossfade.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SegmentPlan {
    pub gains: Vec<f32>,
    pub blend: Vec<f32>,
    pub keep_from: usize,
}

pub(crate) fn plan_segment(program: &Program, index: usize) -> SegmentPlan {
    let s = &program.segments[index];
    let mut plan = SegmentPlan {
        gains: Vec::new(),
        blend: Vec::new(),
        keep_from: s.frames as usize,
    };
    for k in 0..s.frames {
        let frame = program.plan(s.start + k);
        plan.gains.push(frame.gain);
        if let [first, second] = frame.layers[..] {
            if second.segment == index {
                plan.blend.push(second.weight);
            } else if first.segment == index && plan.keep_from == s.frames as usize {
                plan.keep_from = k as usize;
            }
        }
    }
    plan
}

/// `dst = dst * (1 - weight) + src * weight` on RGB; alpha is opaque.
pub(crate) fn mix_into(dst: &mut [u8], src: &[u8], weight: f32) {
    for (i, (d, s)) in dst.iter_mut().zip(src).enumerate() {
        *d = if i % 4 == 3 {
            255
        } else {
            (*d as f32 * (1.0 - weight) + *s as f32 * weight).round() as u8
        };
    }
}

pub(crate) fn apply_gain(px: &mut [u8], gain: f32) {
    if gain >= 1.0 {
        return;
    }
    for (i, v) in px.iter_mut().enumerate() {
        *v = if i % 4 == 3 {
            255
        } else {
            (*v as f32 * gain).round() as u8
        };
    }
}

/// Receives raw RGBA frames of one segment and writes composited program frames.
pub(crate) struct Compositor<'a> {
    out: &'a mut dyn Write,
    size: usize,
    buf: Vec<u8>,
    k: usize,
    plan: SegmentPlan,
    previous: Vec<Vec<u8>>,
    /// Frames held back to dissolve into the next segment.
    pub tail: Vec<Vec<u8>>,
}

impl<'a> Compositor<'a> {
    pub fn new(
        out: &'a mut dyn Write,
        size: usize,
        plan: SegmentPlan,
        previous: Vec<Vec<u8>>,
    ) -> Self {
        Self {
            out,
            size,
            buf: Vec::new(),
            k: 0,
            plan,
            previous,
            tail: Vec::new(),
        }
    }
}

impl Write for Compositor<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        while self.buf.len() >= self.size {
            let mut px: Vec<u8> = self.buf.drain(..self.size).collect();
            let k = self.k;
            self.k += 1;
            if let (Some(w), Some(old)) = (self.plan.blend.get(k), self.previous.get(k)) {
                let mut acc = old.clone();
                mix_into(&mut acc, &px, *w);
                px = acc;
            }
            if k >= self.plan.keep_from {
                self.tail.push(px);
            } else {
                apply_gain(&mut px, self.plan.gains.get(k).copied().unwrap_or(1.0));
                self.out.write_all(&px)?;
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

fn check_sources(docs: &[SceneDocument], program: &Program) -> Result<(), String> {
    if docs.len() != program.segments.len() {
        return Err("Expected one scene per shot".into());
    }
    for (i, (doc, s)) in docs.iter().zip(&program.segments).enumerate() {
        let length = super::validate(doc).map_err(|e| format!("Shot {i}: {e}"))?;
        if s.source_out(program.fps) > length + 0.5 / program.fps as f32 + 1e-4 {
            return Err(format!(
                "Shot {i} trims past the end of its track ({length:.3} s)"
            ));
        }
    }
    Ok(())
}

/// Render 1-6 program times per format as PNG, compositing transitions like the export.
pub fn storyboard(
    docs: &[SceneDocument],
    program: &Program,
    times: &[f32],
    format: VideoFormat,
    framing: Framing,
) -> Result<Vec<Vec<u8>>, String> {
    check_sources(docs, program)?;
    if !(1..=6).contains(&times.len())
        || times
            .iter()
            .any(|t| !(0.0..=program.duration()).contains(t))
    {
        return Err("Choose 1-6 times inside the program".into());
    }
    let mut images = Vec::new();
    for (w, h) in format.sizes(360) {
        for &t in times {
            let plan = program.plan(program.frame_at(t));
            let mut acc: Option<Vec<u8>> = None;
            for layer in &plan.layers {
                let mut raw = Vec::new();
                frames(
                    &docs[layer.segment],
                    &[layer.source_time],
                    w,
                    h,
                    framing,
                    Some(&mut raw),
                )?;
                match &mut acc {
                    None => acc = Some(raw),
                    Some(px) => mix_into(px, &raw, layer.weight),
                }
            }
            let mut px = acc.ok_or("Empty program frame")?;
            apply_gain(&mut px, plan.gain);
            let img = image::RgbaImage::from_raw(w, h, px).ok_or("Unexpected frame size")?;
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            images.push(png);
        }
    }
    Ok(images)
}

/// Export the program to new MP4 files. `mix` is an existing PCM WAV and its program
/// offset in seconds; without it the video has no audio track. Nothing is synthesised.
pub fn export(
    docs: &[SceneDocument],
    program: &Program,
    outputs: Vec<VideoOutput>,
    framing: Framing,
    mix: Option<(&Path, f32)>,
) -> Result<Vec<VideoOutput>, String> {
    check_sources(docs, program)?;
    let fps = program.fps;
    let checked = outputs
        .iter()
        .map(|o| validate_output(&o.path, o.width, o.height, fps))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some((wav, offset)) = mix {
        if !wav.is_file() || !offset.is_finite() {
            return Err("The mix must be an existing WAV file with a finite offset".into());
        }
    }
    let mut done = Vec::new();
    for (mut o, out) in outputs.into_iter().zip(checked) {
        let tmp = out.with_extension(format!("{}.partial.mp4", uuid::Uuid::new_v4()));
        let mut cmd =
            Command::new(std::env::var_os("LURO_FFMPEG").unwrap_or_else(|| "ffmpeg".into()));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args([
            "-nostdin", "-v", "error", "-n", "-f", "rawvideo", "-pix_fmt", "rgba", "-s",
        ])
        .arg(format!("{}x{}", o.width, o.height))
        .args(["-r", &fps.to_string(), "-i", "pipe:0"]);
        match mix {
            Some((wav, offset)) => {
                if offset > 0.0 {
                    cmd.arg("-itsoffset").arg(format!("{offset:.6}"));
                } else if offset < 0.0 {
                    cmd.arg("-ss").arg(format!("{:.6}", -offset));
                }
                cmd.arg("-i")
                    .arg(wav)
                    .args([
                        "-map", "0:v:0", "-map", "1:a:0", "-c:a", "aac", "-b:a", "192k", "-t",
                    ])
                    .arg(format!("{:.6}", program.duration()));
            }
            None => {
                cmd.arg("-an");
            }
        }
        let mut child = cmd
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "17",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ])
            .arg(&tmp)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| format!("Install FFmpeg or set LURO_FFMPEG: {e}"))?;
        let mut input = child.stdin.take().ok_or("FFmpeg input unavailable")?;
        let size = (o.width * o.height * 4) as usize;
        let mut result = Ok(());
        let mut previous = Vec::new();
        for (i, s) in program.segments.iter().enumerate() {
            let times: Vec<f32> = (0..s.frames).map(|k| s.source_time(k, fps)).collect();
            let mut comp = Compositor::new(&mut input, size, plan_segment(program, i), previous);
            result = frames(
                &docs[i],
                &times,
                o.width,
                o.height,
                framing,
                Some(&mut comp),
            )
            .map(|_| ());
            if result.is_ok() && (comp.k != s.frames as usize || !comp.buf.is_empty()) {
                result = Err("Renderer returned an unexpected frame count".into());
            }
            previous = std::mem::take(&mut comp.tail);
            if result.is_err() {
                break;
            }
        }
        drop(input);
        let status = child.wait().map_err(|e| e.to_string())?;
        if result.is_err() || !status.success() {
            let _ = std::fs::remove_file(&tmp);
            result?;
            return Err(format!("FFmpeg exited with {status}"));
        }
        std::fs::hard_link(&tmp, &out).map_err(|e| {
            format!(
                "Cannot publish {}. Render at {}: {e}",
                out.display(),
                tmp.display()
            )
        })?;
        let _ = std::fs::remove_file(&tmp);
        o.path = out;
        o.frames = program.frames as usize;
        done.push(o);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::production::{Edit, Shot, Transition, TransitionKind};

    fn program() -> Program {
        let shot = |a, b, kind, duration| Shot {
            scene: "scenes/a.lscene".into(),
            source_in: a,
            source_out: b,
            transition: Transition { kind, duration },
            label: String::new(),
        };
        Edit {
            title: String::new(),
            fps: 24,
            shots: vec![
                shot(0.0, 2.0, TransitionKind::Cut, 0.0),
                shot(1.0, 3.0, TransitionKind::Crossfade, 0.5),
                shot(0.0, 1.0, TransitionKind::DipToBlack, 0.5),
            ],
            mix: None,
        }
        .assemble()
        .unwrap()
    }

    #[test]
    fn pixel_math_rounds_deterministically_and_keeps_alpha() {
        let mut a = vec![0, 100, 200, 7];
        mix_into(&mut a, &[255, 100, 0, 9], 0.5);
        assert_eq!(a, [128, 100, 100, 255]);
        apply_gain(&mut a, 0.5);
        assert_eq!(a, [64, 50, 50, 255]);
        let mut b = vec![10, 20, 30, 255];
        apply_gain(&mut b, 1.0);
        assert_eq!(b, [10, 20, 30, 255]);
    }

    #[test]
    fn segments_composite_into_exact_program_frames() {
        let p = program();
        let plans: Vec<_> = (0..3).map(|i| plan_segment(&p, i)).collect();
        assert_eq!(
            (plans[0].keep_from, plans[1].keep_from, plans[2].keep_from),
            (36, 48, 24)
        );
        assert_eq!(plans[1].blend.len(), 12);
        let mut out = Vec::new();
        let mut previous = Vec::new();
        for (i, value) in [0u8, 200, 100].into_iter().enumerate() {
            let mut comp = Compositor::new(&mut out, 4, plans[i].clone(), previous);
            for _ in 0..p.segments[i].frames {
                comp.write_all(&[value, value, value, 255]).unwrap();
            }
            previous = std::mem::take(&mut comp.tail);
        }
        let frames: Vec<u8> = out.chunks(4).map(|px| px[0]).collect();
        assert_eq!(frames.len(), p.frames as usize);
        assert_eq!(frames[35], 0);
        assert_eq!(frames[36], 15, "1/13 of the incoming shot");
        assert_eq!(frames[47], 185);
        assert_eq!(frames[48], 200);
        assert_eq!(frames[83], 29, "dip out");
        assert_eq!(frames[84], 14, "dip in");
        assert_eq!(frames[107], 100);
    }
}
