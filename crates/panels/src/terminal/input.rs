use super::*;
use aurora_theme as theme;
use aurora_ui::{self as ui,menu::{self,ContextMenuExt as _}};
use gpui_kit::prelude::FluentBuilder as _;
use std::ops::Range;

/// The kept lines, as the shared scrollbar reads a list: offsets run from zero
/// at the oldest line downwards.
#[derive(Clone)]
struct History { grid:Arc<Mutex<Screen>>, bounds:Bounds<Pixels>, row:Pixels }

impl ui::ScrollPlace for History {
    fn view(&self)->Bounds<Pixels>{self.bounds}
    fn more(&self)->Point<Pixels>{
        let screen=self.grid.lock();
        // A full-screen program keeps no lines of its own.
        let lines=if screen.vt().alternate_screen(){0}else{screen.vt().scrollback_len()};
        point(Pixels::default(),self.row*lines as f32)
    }
    fn offset(&self)->Point<Pixels>{
        let screen=self.grid.lock();
        let above=screen.vt().scrollback_len().saturating_sub(screen.vt().scrollback());
        point(Pixels::default(),-self.row*above as f32)
    }
    fn set(&self,offset:Point<Pixels>){
        if self.row<=Pixels::default(){return;}
        let mut screen=self.grid.lock();
        let above=(-offset.y/self.row).round().max(0.) as isize;
        let back=screen.vt().scrollback_len() as isize-above;
        let now=screen.vt().scrollback() as isize;
        screen.scroll(back-now);
    }
}

fn encode(key:&Keystroke,app:bool)->Option<String>{
    let k=key.key.as_str();
    if key.modifiers.control && k.len()==1 && k.as_bytes()[0].is_ascii_alphabetic(){
        return Some(char::from(k.as_bytes()[0]&31).to_string());
    }
    let text=match k {
        "enter"=>"\r", "escape"=>"\x1b", "tab" if key.modifiers.shift=>"\x1b[Z", "tab"=>"\t",
        "backspace"=>"\x7f","delete"=>"\x1b[3~", "insert"=>"\x1b[2~", "space"=>" ",
        "pageup"=>"\x1b[5~", "pagedown"=>"\x1b[6~", "home"=>"\x1b[H", "end"=>"\x1b[F",
        "up"|"down"|"right"|"left"=>{
            let dir=match k {"up"=>'A',"down"=>'B',"right"=>'C',_=>'D'};
            return Some(format!("\x1b{}{dir}",if app {'O'} else {'['}));
        }
        "f1"=>"\x1bOP","f2"=>"\x1bOQ","f3"=>"\x1bOR","f4"=>"\x1bOS",
        "f5"=>"\x1b[15~","f6"=>"\x1b[17~","f7"=>"\x1b[18~","f8"=>"\x1b[19~",
        "f9"=>"\x1b[20~","f10"=>"\x1b[21~","f11"=>"\x1b[23~","f12"=>"\x1b[24~",
        _=>key.key_char.as_deref().or_else(||(k.chars().count()==1).then_some(k))?,
    };
    Some(if key.modifiers.alt {format!("\x1b{text}")}else{text.into()})
}

fn typed(key:&Keystroke)->bool{
    // Control with Alt is AltGr, which types characters too.
    let m=key.modifiers;
    m.control==m.alt && !m.platform && key.key_char.as_deref().is_some_and(|c|!c.is_empty() && !c.chars().any(char::is_control))
}

impl EntityInputHandler for Terminal {
    fn text_for_range(&mut self,_:Range<usize>,_:&mut Option<Range<usize>>,_:&mut Window,_:&mut Context<Self>)->Option<String>{None}
    fn selected_text_range(&mut self,_:bool,_:&mut Window,_:&mut Context<Self>)->Option<UTF16Selection>{
        Some(UTF16Selection{range:0..0,reversed:false})
    }
    // The input method shows what is being composed in its own window.
    fn marked_text_range(&self,_:&mut Window,_:&mut Context<Self>)->Option<Range<usize>>{None}
    fn unmark_text(&mut self,_:&mut Window,_:&mut Context<Self>){}
    fn replace_text_in_range(&mut self,_:Option<Range<usize>>,text:&str,_:&mut Window,cx:&mut Context<Self>){
        if !text.is_empty(){self.send(text.into(),cx);}
    }
    fn replace_and_mark_text_in_range(&mut self,_:Option<Range<usize>>,_:&str,_:Option<Range<usize>>,_:&mut Window,_:&mut Context<Self>){}
    /// Where the input method puts its window: at the cursor.
    fn bounds_for_range(&mut self,_:Range<usize>,_:Bounds<Pixels>,_:&mut Window,_:&mut Context<Self>)->Option<Bounds<Pixels>>{
        let (row,col)=self.with_screen(|s|s.vt().cursor_position())?;
        Some(Bounds::new(self.bounds.origin+point(self.cell.width*f32::from(col),self.cell.height*f32::from(row)),self.cell))
    }
    fn character_index_for_point(&mut self,_:Point<Pixels>,_:&mut Window,_:&mut Context<Self>)->Option<usize>{None}
}

impl Terminal {
    pub(super) fn at(&self,p:Point<Pixels>)->Cell {
        let point=p-self.bounds.origin;
        (((point.y/self.cell.height).floor() as u16).min(self.dims.0-1),((point.x/self.cell.width).floor() as u16).min(self.dims.1-1))
    }
    fn copy(&mut self,keep:bool,cx:&mut Context<Self>)->bool{
        if let Some(grid)=self.grid(){
            let mut s=grid.lock();
            if let Some(text)=s.text(){
                if !text.is_empty(){cx.write_to_clipboard(ClipboardItem::new_string(text));}
                if !keep{s.deselect();cx.notify();}
                return true;
            }
        }
        false
    }
    fn send(&mut self,text:String,cx:&mut Context<Self>){
        if let Some(g)=self.grid(){let mut s=g.lock();s.end();s.deselect();}
        if let Some(s)=self.current_mut(){s.send(Request::Write(text));}
        cx.notify();
    }
    fn paste(&mut self,cx:&mut Context<Self>){
        if let Some(text)=cx.read_from_clipboard().and_then(|c|c.text()) {
            if let Some(data)=self.with_screen(|s|s.paste(&text)){self.send(data,cx);}
        }
    }
    fn key(&mut self,e:&KeyDownEvent,w:&mut Window,cx:&mut Context<Self>){
        let key=&e.keystroke;let m=key.modifiers;
        if m.platform{return;}
        let ctrl=m.control && !m.alt;
        match key.key.as_str(){
            "c" if ctrl && (self.copy(m.shift,cx) || m.shift)=>{},
            "l" if ctrl && m.shift && self.add_to_message(w,cx)=>{},
            "v" if ctrl=>self.paste(cx),
            "="|"+"|"-"|"_"|"0" if ctrl=>{
                let size=f32::from(theme::get(cx).roles.get(theme::Role::Code).size);
                let (low,high)=theme::CODE_SIZE_LIMITS;
                self.zoom=match key.key.as_str(){"0"=>0,"-"|"_"=>self.zoom-1,_=>self.zoom+1}.clamp((low-size) as i16,(high-size) as i16);
            }
            "home"|"end" if ctrl && m.shift=>if let Some(grid)=self.grid(){grid.lock().scroll(if key.key=="home"{isize::MAX}else{isize::MIN});},
            _=>{
                // A key that types a character is left alone: Windows then hands over
                // the character itself, which is also how input methods, the emoji
                // panel and other keyboards deliver theirs.
                if typed(key){return;}
                let app=self.with_screen(|s|s.vt().application_cursor()).unwrap_or_default();
                let Some(text)=encode(key,app) else{return;};
                self.send(text,cx);
            }
        }
        cx.notify();cx.stop_propagation();
    }
    pub(super) fn surface(&self,window:&mut Window,cx:&Context<Self>)->AnyElement {
        let weak=cx.weak_entity();
        let selected=self.with_screen(|s|s.text().is_some()).unwrap_or(false);
        let offered=self.offers_add();
        // The scrollbar over the kept lines, as today's terminal has one.
        let history=self.grid().map(|grid|History{grid,bounds:self.bounds,row:self.cell.height});
        div().id("vt").debug_selector(||"vt".into()).relative().size_full().track_focus(&self.focus)
            .cursor_text().overflow_hidden().on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left,cx.listener(|t,e:&MouseDownEvent,w,cx|{
                t.focus(w,cx);let p=t.at(e.position);
                if let Some(g)=t.grid(){
                    let mut s=g.lock();
                    s.deselect();
                    if e.modifiers.control { if let Some(link)=s.link(p){ui::open_link(&link,w,cx);} }
                    else { t.drag=Some(p); }
                }
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|t,e:&MouseMoveEvent,_,cx|{
                if e.pressed_button!=Some(MouseButton::Left){t.drag=None;return;}
                if let (Some(a),Some(g))=(t.drag,t.grid()){g.lock().select(a,t.at(e.position));cx.notify();}
            }))
            .on_mouse_up(MouseButton::Left,cx.listener(|t,_,_,cx|{t.drag=None;cx.notify();}))
            // A program that uses the mouse keeps its right click; Shift asks
            // for the menu. Heard before the menu's own listener.
            .on_mouse_down(MouseButton::Right,cx.listener(|t,e:&MouseDownEvent,w,cx|{
                if !e.modifiers.shift && t.with_screen(|s|s.vt().mouse_reporting()).unwrap_or(false){
                    t.focus(w,cx);t.right_button(e.position,true,cx);cx.stop_propagation();
                }
            }))
            .on_mouse_up(MouseButton::Right,cx.listener(|t,e:&MouseUpEvent,_,cx|{
                if !e.modifiers.shift && t.with_screen(|s|s.vt().mouse_reporting()).unwrap_or(false){
                    t.right_button(e.position,false,cx);
                }
            }))
            .on_scroll(cx.listener(|t,e:&ScrollEvent,_,cx|{
                let delta=e.delta.pixel_delta(t.cell.height).y/t.cell.height;
                if delta==0. || e.modifiers.control{return;}
                let lines=delta.abs().ceil().copysign(delta) as isize;
                if let Some(g)=t.grid(){if g.lock().scroll(lines){cx.notify();cx.stop_propagation();}}
            }))
            .child(self.paint_grid(window,cx))
            .children(history.map(|history|ui::scroll_bars("term-history",&history)))
            .children(self.add_button(cx))
            .context_menu(move |m,_,_|{
                let copy=weak.clone();let paste=weak.clone();let all=weak.clone();let clear=weak.clone();
                let add=weak.clone();
                menu::roomy(m).item(menu::act(ui::Name::Copy,"Copy").disabled(!selected).on_click(move |_,_,cx|{let _=copy.update(cx,|t,cx|t.copy(false,cx));}))
                    .item(menu::act(ui::Name::Paste,"Paste").on_click(move |_,_,cx|{let _=paste.update(cx,|t,cx|t.paste(cx));}))
                    .when(offered,|m|m.item(menu::act(ui::Name::Message,"Add to message").disabled(!selected).on_click(move |_,w,cx|{let _=add.update(cx,|t,cx|t.add_to_message(w,cx));})))
                    .item(menu::act(ui::Name::SelectAll,"Select all").on_click(move |_,_,cx|{let _=all.update(cx,|t,cx|{if let Some(g)=t.grid(){g.lock().all();cx.notify();}});}))
                    .separator().item(menu::danger_item("Clear terminal…").on_click(move |_,w,cx|{
                        let clear=clear.clone();
                        ui::confirm(w,cx,ui::Confirm{title:"Clear terminal?".into(),message:"This removes the screen and scrollback, but keeps the shell running.".into(),action:"Clear terminal".into(),destructive:true},move |_,cx|{
                            let _=clear.update(cx,|t,cx|if let Some(g)=t.grid(){*g.lock()=Screen::new(t.dims.0,t.dims.1);cx.notify();});
                        });
                    }))
            }).into_any_element()
    }
}
