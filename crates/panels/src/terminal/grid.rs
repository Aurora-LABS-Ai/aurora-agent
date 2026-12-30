//! Paint only the current viewport. VT cells, not byte offsets or Unicode scalar
//! counts, position subsequent runs after wide glyphs and combining marks.
use super::*;
use aurora_theme as theme;
use super::screen::Color;

fn colour(c:Color, fallback:Hsla, palette:&theme::Terminal)->Hsla {
    let (r,g,b)=match c {
        Color::Default=>return fallback,
        Color::Idx(i @ 0..=15)=>return palette.ansi[i as usize],
        // Protocol-defined xterm cube, grayscale and true colour from the PTY.
        Color::Idx(i @ 16..=231)=>{
            let component=|n:u8| if n==0 {0} else {55+40*n};
            let n=i-16; (component(n/36),component(n/6%6),component(n%6))
        }
        Color::Idx(i)=>{let v=8+10*(i-232);(v,v,v)}
        Color::Rgb(r,g,b)=>(r,g,b),
    };
    let norm=|v:u8|f32::from(v)/f32::from(u8::MAX);
    Rgba{r:norm(r),g:norm(g),b:norm(b),a:1.}.into()
}

struct Run { col:u16, text:String, ink:Hsla, bold:bool, italic:bool, underline:bool }
struct Row { fills:Vec<(u16,Hsla)>, runs:Vec<Run> }
fn visible(s:&Screen,t:&theme::Theme,focused:bool)->Vec<Row>{
    let screen=s.vt(); let (rows,cols)=s.size(); let p=&t.terminal;
    let cursor=(!screen.hide_cursor() && screen.scrollback()==0).then(||screen.cursor_position());
    (0..rows).map(|y|{
        let mut row=Row{fills:vec![],runs:vec![]};
        let mut join=false;
        for x in 0..cols {
            let Some(c)=screen.cell(y,x) else {continue;};
            let mut ink=colour(c.fgcolor(),p.foreground,p);
            let mut bg=colour(c.bgcolor(),t.color.conversation,p);
            if c.inverse(){std::mem::swap(&mut ink,&mut bg);}
            if s.selected((y,x)){bg=p.selection;}
            if cursor==Some((y,x)) && focused {bg=p.cursor;ink=p.cursor_accent;}
            if bg!=t.color.conversation {row.fills.push((x,bg));}
            let ch=c.contents();let ch=ch.as_str();
            if c.is_wide_continuation() || ch.is_empty(){join=false;continue;}
            let ascii=ch.is_ascii() && ch.len()==1;
            if let Some(r)=row.runs.last_mut().filter(|r| join && ascii && r.ink==ink && r.bold==c.bold() && r.italic==c.italic() && r.underline==c.underline()) {
                r.text.push_str(ch);
            } else {
                row.runs.push(Run{col:x,text:ch.into(),ink,bold:c.bold(),italic:c.italic(),underline:c.underline()});
            }
            join=ascii;
        }
        row
    }).collect()
}

impl Terminal {
    pub(super) fn paint_grid(&self,window:&mut Window,cx:&Context<Self>)->impl IntoElement {
        let t=theme::get(cx);
        let font=font(t.code_font.clone());
        let font_size=(t.roles.get(theme::Role::Code).size+px(self.zoom as f32)).clamp(px(theme::CODE_SIZE_LIMITS.0),px(theme::CODE_SIZE_LIMITS.1));
        let id=cx.text_system().resolve_font(&font);
        let width=cx.text_system().advance(id,font_size,'M').map(|s|s.width).unwrap_or(font_size);
        let height=(cx.text_system().ascent(id,font_size)+cx.text_system().descent(id,font_size)).max(font_size*theme::LINE_TIGHT).ceil();
        let cell=size(width,height);
        let grid=self.grid();
        let focused=self.focus.is_focused(window) && self.current().is_some_and(|s|s.exit.is_none());
        let entity=cx.entity();let focus=self.focus.clone();
        let weak=cx.weak_entity();let previous=(self.bounds,self.cell);
        canvas(move |bounds,_,cx| {
            if previous!=(bounds,cell) {
                cx.defer(move |cx| {let _=weak.update(cx,|term,cx| {
                    term.bounds=bounds;term.cell=cell;
                    let cols=(bounds.size.width/cell.width).floor().max(1.) as u16;
                    let rows=(bounds.size.height/cell.height).floor().max(1.) as u16;
                    term.dims=(rows,cols);
                    term.activate(term.active,cx);
                });});
            }
        },move |bounds,_,window,cx| {
            window.handle_input(&focus,ElementInputHandler::new(bounds,entity),cx);
            let Some(grid)=grid else{return;};
            let t=theme::get(cx);
            // Release the parser before shaping: long glyph runs must never
            // block the stream reader or hold two complete terminal copies.
            let (lines,cursor)={
                let s=grid.lock();
                (visible(&s,t,focused),(!focused && !s.vt().hide_cursor() && s.vt().scrollback()==0).then(||s.vt().cursor_position()))
            };
            let outline=t.terminal.cursor;
            for (y,row) in lines.into_iter().enumerate(){
                let origin=|col:u16|bounds.origin+point(cell.width*f32::from(col),cell.height*y as f32);
                for (x,bg) in row.fills {window.paint_quad(fill(Bounds::new(origin(x),cell),bg));}
                for run in row.runs {
                    let mut face=font.clone();
                    if run.bold {face.weight=theme::WEIGHT_BOLD;}
                    if run.italic {face.style=FontStyle::Italic;}
                    let style=TextRun { len:run.text.len(),font:face,color:run.ink,background_color:None,
                        underline:run.underline.then_some(UnderlineStyle{thickness:theme::stroke::HAIRLINE,color:Some(run.ink),wavy:false}),strikethrough:None };
                    let line=window.text_system().shape_line(run.text.into(),font_size,&[style],None);
                    if let Err(e)=line.paint(origin(run.col),cell.height,TextAlign::Left,None,window,cx){eprintln!("Terminal glyph: {e}");}
                }
                if let Some((_,x))=cursor.filter(|(r,_)|*r as usize==y){
                    window.paint_quad(outline_quad(origin(x),cell,outline));
                }
            }
        }).size_full()
    }
}
fn outline_quad(p:Point<Pixels>,cell:Size<Pixels>,ink:Hsla)->PaintQuad {
    outline(Bounds::new(p,cell),ink,BorderStyle::Solid).border_widths(theme::stroke::HAIRLINE)
}
