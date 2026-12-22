use luro_core::{score::Take, CinematicTrack};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

pub fn generate(track: &mut CinematicTrack) -> Result<(), String> {
    track.score.validate(track)?;
    let mut pending = Vec::new();
    let score = &track.score;
    let mut takes:Vec<Option<Take>>=score.lines.iter().map(|line|{
        let key=score.key(line);
        let old=track.takes.iter().find(|t|t.key==key).cloned();
        if old.is_none(){
            pending.push(serde_json::json!({"line":line,"key":key,"voice":score.voice(line),"source":score.source,"language":score.language}));
        }
        old
    }).collect();
    if !pending.is_empty() {
        let root = std::env::var_os("LURO_VOICES")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".luro/voices"));
        let python = root.join(if cfg!(windows) {
            "env/Scripts/python.exe"
        } else {
            "env/bin/python"
        });
        let mut cmd = Command::new(python);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .args(["-I", "-X", "utf8", "-c", include_str!("speech.py")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Run tools/setup_voices.py or set LURO_VOICES: {e}"))?;
        let input = serde_json::to_vec(&pending).map_err(|e| e.to_string())?;
        let sent = child.stdin.take().unwrap().write_all(&input);
        let result = child.wait_with_output().map_err(|e| e.to_string())?;
        if !result.status.success() {
            let msg = String::from_utf8_lossy(&result.stderr);
            return Err(format!(
                "Piper: {}",
                msg.lines().last().unwrap_or("voice worker failed")
            ));
        }
        sent.map_err(|e| e.to_string())?;
        let mut new = serde_json::from_slice::<Vec<Take>>(&result.stdout)
            .map_err(|e| format!("Piper output: {e}"))?
            .into_iter();
        for slot in &mut takes {
            if slot.is_none() {
                *slot = new.next();
            }
        }
    }
    let generated = takes
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("Missing voice")?;
    let old = std::mem::replace(&mut track.takes, generated);
    if let Err(e) = track.check_takes() {
        track.takes = old;
        return Err(e);
    }
    Ok(())
}
