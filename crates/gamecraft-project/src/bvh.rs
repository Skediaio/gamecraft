//! A BVH file read: the public, documented text format of a motion capture (Meredith and
//! Maddock, *Motion Capture File Formats Explained*, 2001; `docs/design/mocap.md`). A
//! [`Motion`] is a hierarchy of joints, each with the offset of its frame from its parent's and
//! the channels it animates (position and rotation), and frames of numbers: one line a frame,
//! the channels of the joints in the order the hierarchy lists them. Rotations are Euler angles
//! in degrees, applied in the order the joint lists its channels; the first frame is at 0 s.
//!
//! **Everything hostile is a sentence, never a panic**: a file anyone can write is read within
//! caps (joints, frames, numbers, sizes), and what is broken names the joint, the frame and the
//! number. No unit is assumed (the retargeting scales by the legs), no facing, no axis.

/// Most joints a file may have, end sites included: the size of a joint matrix palette
/// ([`crate::skin::MAX_JOINTS`]).
pub const MAX_JOINTS: usize = crate::skin::MAX_JOINTS;
/// Most frames a file may have; more and the motion is cut there (the count says how many the
/// file had).
pub const MAX_FRAMES: usize = 50_000;
/// Most numbers of motion data a file may have (frames times channels); more and it is refused.
pub const MAX_VALUES: usize = 4_000_000;
/// Most bytes read: a file anyone can write is not tokenised beyond this.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Most characters of a joint's name that are kept.
pub const MAX_NAME_CHARS: usize = 128;
/// Largest magnitude of an offset or a channel value.
const MAX_NUMBER: f64 = 1e9;

/// One channel of a joint: a position along an axis (metres or the file's unit) or a rotation
/// about one (degrees).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Xpos,
    Ypos,
    Zpos,
    Xrot,
    Yrot,
    Zrot,
}

impl Channel {
    /// The channel as a BVH file names it, in its usual capitalisation.
    pub fn name(self) -> &'static str {
        match self {
            Self::Xpos => "Xposition",
            Self::Ypos => "Yposition",
            Self::Zpos => "Zposition",
            Self::Xrot => "Xrotation",
            Self::Yrot => "Yrotation",
            Self::Zrot => "Zrotation",
        }
    }

    /// The axis the channel moves or turns about: 0 for x, 1 for y, 2 for z.
    pub fn axis(self) -> usize {
        match self {
            Self::Xpos | Self::Xrot => 0,
            Self::Ypos | Self::Yrot => 1,
            Self::Zpos | Self::Zrot => 2,
        }
    }

    /// Whether it is a rotation.
    pub fn is_rotation(self) -> bool {
        matches!(self, Self::Xrot | Self::Yrot | Self::Zrot)
    }

    fn parse(word: &str) -> Option<Self> {
        Some(match word.to_ascii_lowercase().as_str() {
            "xposition" => Self::Xpos,
            "yposition" => Self::Ypos,
            "zposition" => Self::Zpos,
            "xrotation" => Self::Xrot,
            "yrotation" => Self::Yrot,
            "zrotation" => Self::Zrot,
            _ => return None,
        })
    }
}

/// A joint of the hierarchy: an offset, the channels it animates, and whether it is an end
/// site (a leaf the file gives only to say where a bone ends: no channels, never a map's
/// target). An end site is named after its joint, `<joint>_End`.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// Its name in the file, cut to [`MAX_NAME_CHARS`] characters.
    pub name: String,
    /// Its parent, an index into [`Motion::joints`]; `None` for the root.
    pub parent: Option<usize>,
    /// Where the joint's frame stands in its parent's, when nothing rotates.
    pub offset: [f64; 3],
    /// The channels in the order the file lists them.
    pub channels: Vec<Channel>,
    /// An end site.
    pub end_site: bool,
}

/// The motion of a file: its joints and its frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    /// The joints in the order the hierarchy lists them, parents first.
    pub joints: Vec<Joint>,
    /// Seconds between two frames.
    pub frame_time: f64,
    /// How many frames there are.
    pub frames: usize,
    /// The numbers, frame after frame: [`Motion::stride`] a frame, the channels of the joints
    /// in the order of [`Motion::joints`].
    pub values: Vec<f64>,
}

impl Motion {
    /// Numbers a frame holds.
    pub fn stride(&self) -> usize {
        self.joints.iter().map(|j| j.channels.len()).sum()
    }

    /// The last frame's time in seconds (0 for one frame).
    pub fn duration(&self) -> f64 {
        self.frames.saturating_sub(1) as f64 * self.frame_time
    }

    /// The value of `channel` of `joint` at `frame`: a number of the file; `None` for a
    /// channel the joint does not have, or a joint or a frame the file does not have.
    pub fn value(&self, frame: usize, joint: usize, channel: Channel) -> Option<f64> {
        let j = self.joints.get(joint)?;
        let within = j.channels.iter().position(|c| *c == channel)?;
        let base = self
            .joints
            .iter()
            .take(joint)
            .try_fold(0usize, |n, j| n.checked_add(j.channels.len()))?;
        self.values
            .get(
                frame
                    .checked_mul(self.stride())?
                    .checked_add(base + within)?,
            )
            .copied()
    }

    /// The children of `joint`, in the file's order.
    pub fn children_of(&self, joint: usize) -> impl Iterator<Item = usize> + '_ {
        self.joints
            .iter()
            .enumerate()
            .filter(move |(_, j)| j.parent == Some(joint))
            .map(|(i, _)| i)
    }
}

/// A motion read from `text`. `Err` says what is wrong, naming the joint, the frame or the
/// number. Frames past [`MAX_FRAMES`] are cut.
pub fn parse(text: &[u8]) -> Result<Motion, String> {
    if text.len() > MAX_FILE_BYTES {
        return Err(format!(
            "the file is {} bytes, more than the {MAX_FILE_BYTES} a motion file may have",
            text.len()
        ));
    }
    let mut t = Tokens { text, at: 0 };
    let mut joints: Vec<Joint> = Vec::new();
    if !t.keyword("HIERARCHY") {
        return Err("the file does not start with HIERARCHY: it is not a BVH motion file".into());
    }
    if !t.keyword("ROOT") {
        return Err("after HIERARCHY the file does not say ROOT: it is not a BVH file".into());
    }
    read_joint(&mut t, None, false, &mut joints)?;
    if !t.keyword("MOTION") {
        return Err("the hierarchy ends without MOTION: the frames are missing".into());
    }
    if !t.keyword("Frames") || !t.symbol(b':') {
        return Err("MOTION is not followed by `Frames: <count>`".into());
    }
    let frames = t
        .count()
        .ok_or("the frame count after `Frames:` is not a whole number")?;
    if frames == 0 {
        return Err("`Frames:` is 0: a motion has at least one frame".into());
    }
    if !t.keyword("Frame") || !t.keyword("Time") || !t.symbol(b':') {
        return Err("the frame count is not followed by `Frame Time: <seconds>`".into());
    }
    let frame_time = t
        .number()
        .ok_or("`Frame Time:` is not followed by a number of seconds")?;
    if !(frame_time > 0.0 && frame_time <= 1.0) {
        return Err(format!(
            "`Frame Time:` is {frame_time}: give the seconds between two frames, more than 0 \
             and at most 1"
        ));
    }
    let stride: usize = joints.iter().map(|j| j.channels.len()).sum();
    if stride == 0 {
        return Err("no joint of the hierarchy has a channel: the motion cannot move".into());
    }
    // More frames than a motion may have are cut.
    let wanted = frames.min(MAX_FRAMES);
    if wanted.saturating_mul(stride) > MAX_VALUES {
        return Err(format!(
            "{frames} frames of {stride} numbers are more than the {MAX_VALUES} a motion may \
             hold; cut the clip"
        ));
    }
    let mut motion = Motion {
        joints,
        frame_time,
        frames: 0,
        values: Vec::new(),
    };
    motion
        .values
        .try_reserve_exact(wanted.saturating_mul(stride))
        .map_err(|_| {
            format!("{frames} frames of {stride} numbers do not fit in memory; cut the clip")
        })?;
    for frame in 0..wanted {
        for i in 0..stride {
            match t.number() {
                Some(v) => motion.values.push(v),
                None => {
                    return Err(format!(
                        "frame {frame}, number {i} of the motion data (the file says {frames} \
                         frames): the data ends here, or it is not a finite number such as 1.5 \
                         or -2"
                    ));
                }
            }
        }
        motion.frames = frame + 1;
    }
    Ok(motion)
}

/// One joint of the hierarchy: its name and its block, and under it its joints and end sites
/// ([`read_joint`]). The joint is pushed before its children are read, so a child's parent
/// index is the joint's place in `joints`.
fn read_joint(
    t: &mut Tokens<'_>,
    parent: Option<usize>,
    end_site: bool,
    joints: &mut Vec<Joint>,
) -> Result<usize, String> {
    if joints.len() >= MAX_JOINTS {
        return Err(format!(
            "the hierarchy has more than {MAX_JOINTS} joints, end sites included: the size of \
             a joint matrix palette"
        ));
    }
    let name = if end_site {
        format!(
            "{}_End",
            parent
                .and_then(|p| joints.get(p))
                .map_or("End", |j| j.name.as_str())
        )
    } else {
        t.name()
            .ok_or("the file ends, or holds a brace, where the name of a joint was expected")?
            .chars()
            .take(MAX_NAME_CHARS)
            .collect()
    };
    let index = joints.len();
    joints.push(Joint {
        name,
        parent,
        offset: [0.0; 3],
        channels: Vec::new(),
        end_site,
    });
    let said = |joints: &[Joint]| joints.get(index).map_or(String::new(), |j| j.name.clone());
    if !t.symbol(b'{') {
        return Err(format!("`{}` is not followed by `{{`", said(joints)));
    }
    let mut offset_read = false;
    loop {
        if t.symbol(b'}') {
            break;
        }
        if t.keyword("OFFSET") {
            for axis in 0..3 {
                let v = t.number().ok_or_else(|| {
                    format!(
                        "an OFFSET of `{}` is not followed by three finite numbers",
                        said(joints)
                    )
                })?;
                if let Some(slot) = joints.get_mut(index).and_then(|j| j.offset.get_mut(axis)) {
                    *slot = v;
                }
            }
            offset_read = true;
        } else if t.keyword("CHANNELS") && !end_site {
            let n = t.count().ok_or_else(|| {
                format!("`{}`: CHANNELS is not followed by a count", said(joints))
            })?;
            if !(1..=6).contains(&n) {
                return Err(format!(
                    "`{}` lists {n} channels: a joint has 1 to 6 (3 for a rotation, 6 for a root)",
                    said(joints)
                ));
            }
            for _ in 0..n {
                let word = t.name().ok_or_else(|| {
                    format!(
                        "`{}`: the file ends, or holds a brace, where a channel was expected",
                        said(joints)
                    )
                })?;
                let Some(channel) = Channel::parse(word) else {
                    return Err(format!(
                        "`{}` has the channel `{}`, which is not one of Xposition, Yposition, \
                         Zposition, Xrotation, Yrotation and Zrotation",
                        said(joints),
                        cut(word)
                    ));
                };
                let joint = joints.get_mut(index).ok_or("the joint is gone")?;
                if joint.channels.contains(&channel) {
                    return Err(format!(
                        "`{}` lists the channel {} twice",
                        joint.name,
                        channel.name()
                    ));
                }
                joint.channels.push(channel);
            }
        } else if t.keyword("JOINT") {
            read_joint(t, Some(index), false, joints)?;
        } else if t.keyword("End") && t.keyword("Site") {
            read_joint(t, Some(index), true, joints)?;
        } else {
            let found = t.word().unwrap_or("");
            return Err(format!(
                "`{}` holds `{}`, which is not part of a BVH joint (expected OFFSET, CHANNELS, \
                 JOINT, End Site or `}}`)",
                said(joints),
                cut(found)
            ));
        }
    }
    if !offset_read {
        return Err(format!(
            "`{}` has no OFFSET: where it stands in its parent is not said",
            said(joints)
        ));
    }
    Ok(index)
}

/// `text` cut to [`MAX_NAME_CHARS`] characters, for a sentence.
fn cut(text: &str) -> String {
    text.chars().take(MAX_NAME_CHARS).collect()
}

/// The words of a file, one at a time: runs of bytes apart from whitespace, with `{`, `}` and
/// `:` as words of their own even when glued to a name.
struct Tokens<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Tokens<'a> {
    fn next(&mut self) -> Option<&'a str> {
        let mut at = self.at;
        let byte = |at: usize| self.text.get(at).copied();
        while byte(at).is_some_and(|b| b.is_ascii_whitespace()) {
            at += 1;
        }
        let first = byte(at)?;
        let len = if matches!(first, b'{' | b'}' | b':') {
            1
        } else {
            let mut end = at;
            while byte(end)
                .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b'{' | b'}' | b':'))
            {
                end += 1;
            }
            end - at
        };
        self.at = at + len;
        std::str::from_utf8(self.text.get(at..at + len)?).ok()
    }

    /// Whether the next word is `word`, whatever its case; it is taken then.
    fn keyword(&mut self, word: &str) -> bool {
        let saved = self.at;
        match self.next() {
            Some(found) if found.eq_ignore_ascii_case(word) => true,
            _ => {
                self.at = saved;
                false
            }
        }
    }

    /// Whether the next word is the single byte `c`; it is taken then.
    fn symbol(&mut self, c: u8) -> bool {
        let saved = self.at;
        let found = matches!(self.next(), Some(w) if w.as_bytes().first() == Some(&c));
        if !found {
            self.at = saved;
        }
        found
    }

    /// The next word, cut to [`MAX_NAME_CHARS`] characters; `None` at the end of the file.
    fn word(&mut self) -> Option<&'a str> {
        let found = self.next()?;
        Some(if found.chars().count() > MAX_NAME_CHARS {
            // The first `MAX_NAME_CHARS` characters, as a slice of the same text.
            let end = found
                .char_indices()
                .nth(MAX_NAME_CHARS)
                .map_or(found.len(), |(i, _)| i);
            found.get(..end).unwrap_or("")
        } else {
            found
        })
    }

    /// The next word as a name: `None` at the end of the file and for a brace or a colon.
    fn name(&mut self) -> Option<&'a str> {
        let found = self.word()?;
        (!found.starts_with(['{', '}', ':'])).then_some(found)
    }

    /// The next word as a finite number within [`MAX_NUMBER`]; `None` otherwise, and the word
    /// is left where it was.
    fn number(&mut self) -> Option<f64> {
        let saved = self.at;
        let v = self.next().and_then(|w| w.parse::<f64>().ok())?;
        if !v.is_finite() || v.abs() > MAX_NUMBER {
            self.at = saved;
            return None;
        }
        Some(v)
    }

    /// The next word as a whole count up to twice [`MAX_FRAMES`]; `None` otherwise.
    fn count(&mut self) -> Option<usize> {
        let v = self.number()?;
        (v >= 0.0 && v.fract() == 0.0 && v <= MAX_FRAMES as f64 * 2.0).then_some(v as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALK: &str = "HIERARCHY\nROOT Hips\n{\n\tOFFSET 0 0 0\n\tCHANNELS 6 Xposition Yposition \
         Zposition Zrotation Yrotation Xrotation\n\tJOINT LeftUpLeg\n\t{\n\t\tOFFSET 2 -6 0\n\t\t\
         CHANNELS 3 Zrotation Yrotation Xrotation\n\t\tEnd Site\n\t\t{\n\t\t\tOFFSET 0 -90 0\n\t\t}\n\t}\n\
         JOINT LowerBack\n\t{\n\t\tOFFSET 0 10 0\n\t\tCHANNELS 3 Zrotation Yrotation Xrotation\n\t}\n}\n\
         MOTION\nFrames: 3\nFrame Time: 0.0333333\n0 100 0 0 0 0 10 0 0 1 0 0\n0 101 1 0 5 0 20 0 0 2 0 0\n\
         0 100 2 0 0 0 30 0 0 3 0 0\n";

    #[test]
    fn a_small_file_reads_with_its_end_site_and_two_children() {
        let m = parse(WALK.as_bytes()).expect("it reads");
        assert_eq!(m.joints.len(), 4);
        assert_eq!(m.joints[0].name, "Hips");
        assert_eq!(m.joints[1].parent, Some(0));
        assert_eq!(m.joints[1].offset, [2.0, -6.0, 0.0]);
        assert_eq!(m.joints[2].name, "LeftUpLeg_End");
        assert!(m.joints[2].end_site);
        assert_eq!(m.joints[2].channels.len(), 0);
        assert_eq!(m.joints[3].name, "LowerBack");
        assert_eq!((m.frames, m.frame_time, m.stride()), (3, 0.0333333, 12));
        assert!((m.duration() - 2.0 * 0.0333333).abs() < 1e-12);
        assert_eq!(m.value(1, 0, Channel::Ypos), Some(101.0));
        assert_eq!(m.value(1, 0, Channel::Yrot), Some(5.0));
        assert_eq!(m.value(1, 1, Channel::Zrot), Some(20.0));
        assert_eq!(m.value(1, 3, Channel::Zrot), Some(2.0));
        assert_eq!(m.value(1, 1, Channel::Xpos), None);
        assert_eq!(m.value(3, 0, Channel::Xpos), None);
        assert_eq!(m.children_of(0).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(m.children_of(2).count(), 0);
    }

    #[test]
    fn broken_files_are_refused_in_words() {
        let cases: [(&str, &str); 13] = [
            ("", "HIERARCHY"),
            ("ROOT Hips {}", "HIERARCHY"),
            ("HIERARCHY JOINT a", "ROOT"),
            (
                "HIERARCHY ROOT Hips { CHANNELS 3 Zrotation Yrotation Xrotation } MOTION \
                 Frames: 1 Frame Time: 0.1 0",
                "OFFSET",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 3 Xrotation } MOTION \
                 Frames: 1 Frame Time: 0.1 0",
                "brace",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 2 Xrotation Xrotation } MOTION \
                 Frames: 1 Frame Time: 0.1 0 0",
                "twice",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Wobble } MOTION Frames: 1 Frame \
                 Time: 0.1 0",
                "Wobble",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 7 Xrotation Xrotation Yrotation \
                 Yrotation Zrotation Zrotation Xposition } MOTION Frames: 1 Frame Time: 0.1 0",
                "7 channels",
            ),
            ("HIERARCHY ROOT Hips { OFFSET 0 0 0 } MOTION", "Frames"),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 0 \
                 Frame Time: 0.1",
                "at least one frame",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 2 \
                 Frame Time: 0 1",
                "Frame Time",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 2 \
                 Frame Time: 0.1 1 nan",
                "frame 1, number 0",
            ),
            (
                "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 2 \
                 Frame Time: 0.1 1",
                "frame 1, number 0",
            ),
        ];
        for (text, words) in cases {
            let why = parse(text.as_bytes()).expect_err(words);
            assert!(why.contains(words), "{words:?} against {why:?}");
        }
    }

    #[test]
    fn braces_glued_to_names_and_case_are_accepted() {
        let text = "hierarchy root Hips{OFFSET 0 0 0 CHANNELS 3 Xrotation Yrotation Zrotation }motion \
                    frames:1 frame time:0.5 1e1 -2 .5";
        let m = parse(text.as_bytes()).expect("it reads");
        assert_eq!(m.values, vec![10.0, -2.0, 0.5]);
        assert_eq!(m.duration(), 0.0);
    }

    #[test]
    fn a_deep_hierarchy_is_refused_at_the_cap() {
        let mut text = String::from("HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 1 Xrotation ");
        for _ in 0..400 {
            text.push_str("JOINT B { OFFSET 0 0 0 CHANNELS 1 Xrotation ");
        }
        text.push_str("MOTION Frames: 1 Frame Time: 0.1 0");
        let why = parse(text.as_bytes()).expect_err("no end");
        assert!(why.contains("256 joints"), "{why}");
    }

    #[test]
    fn long_frames_are_cut_at_the_cap() {
        let mut text = String::from(
            "HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 60000 \
             Frame Time: 0.0083333",
        );
        for i in 0..60_000 {
            text.push_str(&format!(" {i}"));
        }
        let m = parse(text.as_bytes()).expect("it reads");
        assert_eq!(m.frames, MAX_FRAMES);
        assert_eq!(m.values.len(), MAX_FRAMES);
    }
}
