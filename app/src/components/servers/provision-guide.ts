import { BadgeCheck, FlaskConical, ListChecks, ServerCog, Smartphone, Wrench } from "lucide-react";
import type { GuideScreen } from "@/components/guide/Guide";
import type { TourStep } from "@/components/guide/Tour";
import { provisionExample } from "@/components/servers/provision-examples";
import type { useT } from "@/lib/i18n";

/** Las pantallas de Aprovisionar. En el teléfono no corre Ansible: sólo se enseña lo que ahí se puede. */
export function provisionGuide(t: ReturnType<typeof useT>["t"], phone: boolean): { screens: GuideScreen[]; steps: TourStep[] } {
  const screen = (id: string, icon: GuideScreen["icon"]): GuideScreen => ({
    id,
    icon,
    title: t(`common:provisionGuide.${id}.title` as "common:provisionGuide.what.title"),
    body: t(`common:provisionGuide.${id}.body` as "common:provisionGuide.what.body"),
    example: provisionExample(id),
  });
  const step = (target: string): TourStep => ({
    target,
    title: t(`common:provisionGuide.tour.${target}.title` as "common:provisionGuide.tour.source.title"),
    body: t(`common:provisionGuide.tour.${target}.body` as "common:provisionGuide.tour.source.body"),
  });
  if (phone) {
    return {
      screens: [screen("what", ServerCog), screen("phone", Smartphone), screen("phoneApprove", BadgeCheck)],
      // En el teléfono los pedidos no «se corren»: ese texto es el de la computadora.
      steps: [{ ...step("requests"), body: t("common:provisionGuide.tour.requests.phoneBody") }, step("history")],
    };
  }
  return {
    screens: [screen("what", ServerCog), screen("choose", ListChecks), screen("rehearse", FlaskConical), screen("approve", BadgeCheck), screen("failure", Wrench)],
    steps: ["source", "config", "playbook", "rehearse", "output", "requests", "history"].map(step),
  };
}
