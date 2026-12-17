use aurora_net::{ChatMessage, ChatSourceType, ChatType};
use std::collections::VecDeque;
use std::time::SystemTime;
use uuid::Uuid;

const KEPT: usize = 500;

#[derive(Debug, Clone)]
pub struct Line {
    pub number: u64,
    pub at: SystemTime,
    pub object: Uuid,
    pub name: String,
    pub kind: ChatType,
    pub text: String,
}

#[derive(Default)]
pub struct Heard {
    last: u64,
    lines: VecDeque<Line>,
}

impl Heard {
    pub fn offer(&mut self, said: &ChatMessage, me: Uuid) {
        if said.source_type != ChatSourceType::Object || me.is_nil() || said.owner_id != me || said.message.is_empty() {
            return;
        }
        self.last += 1;
        if self.lines.len() == KEPT {
            self.lines.pop_front();
        }
        self.lines.push_back(Line {
            number: self.last,
            at: SystemTime::now(),
            object: said.source_id,
            name: said.from_name.clone(),
            kind: said.chat_type,
            text: said.message.clone(),
        });
    }

    pub fn last(&self) -> u64 {
        self.last
    }

    pub fn after(&self, number: u64) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(move |line| line.number > number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(source_type: ChatSourceType, owner: Uuid, text: &str) -> ChatMessage {
        ChatMessage {
            from_name: "Box".into(),
            source_id: Uuid::from_u128(9),
            owner_id: owner,
            source_type,
            chat_type: ChatType::OwnerSay,
            region: None,
            position: glam::Vec3::ZERO,
            message: text.into(),
        }
    }

    #[test]
    fn only_our_objects_are_heard() {
        let (me, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut heard = Heard::default();
        heard.offer(&said(ChatSourceType::Object, other, "theirs"), me);
        heard.offer(&said(ChatSourceType::Agent, me, "a resident"), me);
        heard.offer(&said(ChatSourceType::Object, Uuid::nil(), "nobody's"), Uuid::nil());
        assert_eq!(heard.last(), 0);
        for number in 0..KEPT + 5 {
            heard.offer(&said(ChatSourceType::Object, me, &number.to_string()), me);
        }
        assert_eq!(heard.after(0).count(), KEPT);
        let last: Vec<_> = heard.after(heard.last() - 1).map(|line| line.text.as_str()).collect();
        assert_eq!(last, ["504"]);
    }
}
