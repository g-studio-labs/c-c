//! El contenido de la guía de Aprovisionar.

use gpui_kit::assets::IconName as Lucide;

use super::guide::{GuideScreen, TourStep};

macro_rules! screen {
    ($icon:ident, $name:literal) => {
        GuideScreen { icon: Lucide::$icon, title: concat!("common:provisionGuide.", $name, ".title"), body: concat!("common:provisionGuide.", $name, ".body") }
    };
}
macro_rules! step {
    ($name:literal) => {
        TourStep { target: $name, title: concat!("common:provisionGuide.tour.", $name, ".title"), body: concat!("common:provisionGuide.tour.", $name, ".body") }
    };
}

pub(crate) const SCREENS: &[GuideScreen] = &[screen!(Server, "what"), screen!(ListChecks, "choose"), screen!(FlaskConical, "rehearse"), screen!(ShieldCheck, "approve"), screen!(Wrench, "failure")];

pub(crate) const STEPS: &[TourStep] = &[step!("source"), step!("config"), step!("playbook"), step!("rehearse"), step!("output"), step!("requests"), step!("history")];
