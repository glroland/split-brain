import type { Me } from "./types";

/** "you", an agent's name, or a shortened person ID: the API gives no names. */
export function actorLabel(actor: string, me: Me): string {
  if (actor === me.actor || me.actors?.includes(actor)) return "you";
  if (actor.startsWith("user:")) return `user ${actor.slice(5, 13)}…`;
  return actor;
}

export function when(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}
