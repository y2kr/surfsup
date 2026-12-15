use glam::Vec3;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct ParsedMap {
    pub entities: Vec<MapEntity>,
}

impl ParsedMap {
    pub fn worldspawn(&self) -> Option<&MapEntity> {
        self.entities
            .iter()
            .find(|e| e.classname().is_some_and(|c| c.eq_ignore_ascii_case("worldspawn")))
    }
}

#[derive(Debug, Clone)]
pub struct MapEntity {
    pub properties: HashMap<String, String>,
    pub brushes: Vec<MapBrush>,
}

impl MapEntity {
    pub fn classname(&self) -> Option<&str> {
        self.properties.get("classname").map(String::as_str)
    }

    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties.get(key).map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct MapBrush {
    pub faces: Vec<MapFace>,
}

#[derive(Debug, Clone)]
pub struct MapFace {
    pub p1: Vec3,
    pub p2: Vec3,
    pub p3: Vec3,
    pub material: String,
}

pub fn parse_map(input: &str) -> Result<ParsedMap, String> {
    let mut parser = Parser::new(input);
    let mut entities = Vec::new();

    loop {
        parser.skip_ws_and_comments();
        if parser.is_eof() {
            break;
        }
        entities.push(parser.parse_entity()?);
    }

    Ok(ParsedMap { entities })
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    fn remaining(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek_char(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn err(&self, msg: impl Into<String>) -> String {
        format!("Map parse error at line {}: {}", self.line, msg.into())
    }

    fn skip_ws_and_comments(&mut self) {
        loop {
            while let Some(ch) = self.peek_char() {
                if ch.is_whitespace() {
                    self.bump_char();
                } else {
                    break;
                }
            }

            if self.remaining().starts_with("//") {
                while let Some(ch) = self.bump_char() {
                    if ch == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn skip_horizontal_ws(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch == ' ' || ch == '\t' || ch == '\r' {
                self.bump_char();
            } else {
                break;
            }
        }
    }

    fn expect_char(&mut self, expected: char) -> Result<(), String> {
        self.skip_ws_and_comments();
        match self.bump_char() {
            Some(ch) if ch == expected => Ok(()),
            Some(ch) => Err(self.err(format!("expected '{}', found '{}'", expected, ch))),
            None => Err(self.err(format!("expected '{}', found end of file", expected))),
        }
    }

    fn parse_quoted_string(&mut self) -> Result<String, String> {
        self.skip_ws_and_comments();
        let start_line = self.line;
        match self.bump_char() {
            Some('"') => {}
            Some(ch) => return Err(self.err(format!("expected '\"', found '{}'", ch))),
            None => return Err(self.err("expected '\"', found end of file")),
        }

        let mut out = String::new();
        while let Some(ch) = self.bump_char() {
            match ch {
                '"' => return Ok(out),
                '\\' => {
                    if let Some(escaped) = self.bump_char() {
                        match escaped {
                            '"' => out.push('"'),
                            '\\' => out.push('\\'),
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            other => {
                                out.push('\\');
                                out.push(other);
                            }
                        }
                    } else {
                        return Err(format!(
                            "Map parse error at line {}: unterminated string literal",
                            start_line
                        ));
                    }
                }
                other => out.push(other),
            }
        }

        Err(format!(
            "Map parse error at line {}: unterminated string literal",
            start_line
        ))
    }

    fn parse_material_name(&mut self) -> Result<String, String> {
        self.skip_ws_and_comments();
        if self.peek_char() == Some('"') {
            return self.parse_quoted_string();
        }

        let start = self.pos;
        while let Some(ch) = self.peek_char() {
            if ch.is_whitespace() || matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '"') {
                break;
            }
            if self.remaining().starts_with("//") {
                break;
            }
            self.bump_char();
        }

        if self.pos == start {
            return Err(self.err("expected texture/material name"));
        }

        Ok(self.src[start..self.pos].to_string())
    }

    fn parse_f32(&mut self) -> Result<f32, String> {
        self.skip_ws_and_comments();
        let start = self.pos;
        while let Some(ch) = self.peek_char() {
            if ch.is_whitespace() || matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '"') {
                break;
            }
            if self.remaining().starts_with("//") {
                break;
            }
            self.bump_char();
        }

        if self.pos == start {
            return Err(self.err("expected number"));
        }

        let token = &self.src[start..self.pos];
        let val: f32 = token
            .parse()
            .map_err(|_| self.err(format!("invalid number '{}'", token)))?;
        if !val.is_finite() {
            return Err(self.err(format!("non-finite number '{}'", token)));
        }
        Ok(val)
    }

    fn parse_vec3(&mut self) -> Result<Vec3, String> {
        self.expect_char('(')?;
        let x = self.parse_f32()?;
        let y = self.parse_f32()?;
        let z = self.parse_f32()?;
        self.expect_char(')')?;
        Ok(Vec3::new(x, y, z))
    }

    fn parse_valve_uv_axis(&mut self) -> Result<(), String> {
        self.expect_char('[')?;
        let _ux = self.parse_f32()?;
        let _uy = self.parse_f32()?;
        let _uz = self.parse_f32()?;
        let _uoff = self.parse_f32()?;
        self.expect_char(']')?;
        Ok(())
    }

    fn skip_optional_face_flags(&mut self) -> Result<(), String> {
        let mut count = 0usize;
        loop {
            self.skip_horizontal_ws();
            if self.is_eof()
                || self.peek_char() == Some('\n')
                || self.remaining().starts_with("//")
                || matches!(self.peek_char(), Some('(') | Some('}'))
            {
                break;
            }
            if count >= 3 {
                return Err(self.err("unexpected extra tokens at end of brush face"));
            }

            let start = self.pos;
            while let Some(ch) = self.peek_char() {
                if ch.is_whitespace() || matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '"') {
                    break;
                }
                if self.remaining().starts_with("//") {
                    break;
                }
                self.bump_char();
            }

            if self.pos == start {
                return Err(self.err("unexpected token at end of brush face"));
            }

            let token = &self.src[start..self.pos];
            let _: f32 = token
                .parse()
                .map_err(|_| self.err(format!("invalid face flag '{}'", token)))?;
            count += 1;
        }
        Ok(())
    }

    fn parse_face(&mut self) -> Result<MapFace, String> {
        let p1 = self.parse_vec3()?;
        let p2 = self.parse_vec3()?;
        let p3 = self.parse_vec3()?;
        let material = self.parse_material_name()?;

        self.skip_ws_and_comments();
        if self.peek_char() == Some('[') {
            self.parse_valve_uv_axis()?;
            self.parse_valve_uv_axis()?;
            let _rot = self.parse_f32()?;
            let _xscale = self.parse_f32()?;
            let _yscale = self.parse_f32()?;
        } else {
            let _xoff = self.parse_f32()?;
            let _yoff = self.parse_f32()?;
            let _rot = self.parse_f32()?;
            let _xscale = self.parse_f32()?;
            let _yscale = self.parse_f32()?;
        }

        self.skip_optional_face_flags()?;

        Ok(MapFace {
            p1,
            p2,
            p3,
            material,
        })
    }

    fn parse_brush(&mut self) -> Result<MapBrush, String> {
        self.expect_char('{')?;
        let mut faces = Vec::new();

        loop {
            self.skip_ws_and_comments();
            match self.peek_char() {
                Some('}') => {
                    self.bump_char();
                    break;
                }
                Some('(') => {
                    faces.push(self.parse_face()?);
                }
                Some(ch) => {
                    return Err(self.err(format!(
                        "expected '(' for brush face or '}}' to close brush, found '{}'",
                        ch
                    )));
                }
                None => return Err(self.err("unexpected end of file inside brush")),
            }
        }

        if faces.len() < 4 {
            return Err(self.err(format!(
                "brush must have at least 4 faces, found {}",
                faces.len()
            )));
        }

        Ok(MapBrush { faces })
    }

    fn parse_entity(&mut self) -> Result<MapEntity, String> {
        self.expect_char('{')?;
        let mut properties = HashMap::new();
        let mut brushes = Vec::new();

        loop {
            self.skip_ws_and_comments();
            match self.peek_char() {
                Some('}') => {
                    self.bump_char();
                    break;
                }
                Some('"') => {
                    let key = self.parse_quoted_string()?;
                    let value = self.parse_quoted_string()?;
                    properties.insert(key, value);
                }
                Some('{') => {
                    brushes.push(self.parse_brush()?);
                }
                Some(ch) => {
                    return Err(self.err(format!(
                        "expected entity property, brush '{{', or '}}', found '{}'",
                        ch
                    )));
                }
                None => return Err(self.err("unexpected end of file inside entity")),
            }
        }

        Ok(MapEntity {
            properties,
            brushes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_standard_quake_map() {
        let src = r##"
// Standard Quake format test
{
"classname" "worldspawn"
"message" "Standard Test"
"author" "tester"
{
( 0 0 64 ) ( 0 64 64 ) ( 64 64 64 ) start_green 0 0 0 1 1
( 0 0 0 ) ( 64 0 0 ) ( 64 64 0 ) platform_dark 0 0 0 1 1 0 0 0
( 64 0 0 ) ( 64 0 64 ) ( 64 64 64 ) common/trigger 16 -8 45 0.5 0.5
( 0 64 0 ) ( 0 64 64 ) ( 0 0 64 ) "#3A7BD5" 0 0 0 1 1 // inline comment
( 64 64 0 ) ( 64 64 64 ) ( 0 64 64 ) ramp_blue 0 0 0 1 1
( 0 0 0 ) ( 0 0 64 ) ( 64 0 64 ) ramp_blue 0 0 0 1 1
}
}
{
"classname" "info_player_start"
"origin" "32 32 66"
"angle" "90"
}
"##;
        let map = parse_map(src).expect("should parse standard map");
        assert_eq!(map.entities.len(), 2);

        let ws = map.worldspawn().expect("worldspawn should exist");
        assert_eq!(ws.property("message"), Some("Standard Test"));
        assert_eq!(ws.property("author"), Some("tester"));
        assert_eq!(ws.brushes.len(), 1);
        assert_eq!(ws.brushes[0].faces.len(), 6);
        assert_eq!(ws.brushes[0].faces[0].material, "start_green");
        assert_eq!(ws.brushes[0].faces[2].material, "common/trigger");
        assert_eq!(ws.brushes[0].faces[3].material, "#3A7BD5");

        let spawn = &map.entities[1];
        assert_eq!(spawn.classname(), Some("info_player_start"));
        assert_eq!(spawn.property("origin"), Some("32 32 66"));
        assert_eq!(spawn.property("angle"), Some("90"));
    }

    #[test]
    fn parse_valve_220_map() {
        let src = r#"
// Game: SurfsUp
// Format: Valve
{
"classname" "worldspawn"
"mapversion" "220"
"message" "Valve 220 Test"
{
( -64 -64 64 ) ( -64 64 64 ) ( 64 64 64 ) ramp_blue [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( -64 -64 0 ) ( 64 -64 0 ) ( 64 64 0 ) ramp_dark [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1 0 0 0
( 64 -64 0 ) ( 64 -64 64 ) ( 64 64 64 ) "accent_white" [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( -64 64 0 ) ( -64 64 64 ) ( -64 -64 64 ) nodraw [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 64 64 0 ) ( 64 64 64 ) ( -64 64 64 ) clip [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( -64 -64 0 ) ( -64 -64 64 ) ( 64 -64 64 ) finish_gold [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
}
}
"#;
        let map = parse_map(src).expect("should parse Valve 220 map");
        let ws = map.worldspawn().expect("worldspawn should exist");
        assert_eq!(ws.property("mapversion"), Some("220"));
        assert_eq!(ws.brushes.len(), 1);
        let faces = &ws.brushes[0].faces;
        assert_eq!(faces.len(), 6);
        assert_eq!(faces[0].p1, Vec3::new(-64.0, -64.0, 64.0));
        assert_eq!(faces[0].p2, Vec3::new(-64.0, 64.0, 64.0));
        assert_eq!(faces[0].p3, Vec3::new(64.0, 64.0, 64.0));
        assert_eq!(faces[2].material, "accent_white");
        assert_eq!(faces[3].material, "nodraw");
        assert_eq!(faces[4].material, "clip");
    }

    #[test]
    fn comments_inside_strings_are_preserved() {
        let src = r#"
{
"classname" "worldspawn"
"description" "surf // fast"
}
"#;
        let map = parse_map(src).expect("should preserve // inside quotes");
        assert_eq!(
            map.worldspawn().and_then(|w| w.property("description")),
            Some("surf // fast")
        );
    }

    #[test]
    fn rejects_invalid_maps() {
        assert!(parse_map("{ \"classname\" \"worldspawn\"").is_err());

        let too_few_faces = r#"
{
"classname" "worldspawn"
{
( 0 0 1 ) ( 0 1 1 ) ( 1 1 1 ) tex 0 0 0 1 1
( 0 0 0 ) ( 1 0 0 ) ( 1 1 0 ) tex 0 0 0 1 1
( 1 0 0 ) ( 1 0 1 ) ( 1 1 1 ) tex 0 0 0 1 1
}
}
"#;
        assert!(parse_map(too_few_faces).is_err());

        let bad_coord = r#"
{
"classname" "worldspawn"
{
( 0 abc 1 ) ( 0 1 1 ) ( 1 1 1 ) tex 0 0 0 1 1
}
}
"#;
        assert!(parse_map(bad_coord).is_err());

        assert!(parse_map("{ \"classname\" \"worldspawn }").is_err());
    }
}
