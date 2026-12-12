import type { CrewMember } from "../../lib/api";

/** A ready-made crew member: everything the editor needs, plus when it works best. */
export type CrewTemplate = Pick<CrewMember, "name" | "avatar" | "color" | "instructions"> & { when: string };

export const CREW_TEMPLATES: CrewTemplate[] = [
  {
    name: "Chief of Staff",
    avatar: "star",
    color: "#3a6ea5",
    when: "Weekday mornings",
    instructions:
      "Each morning, look at my calendar for today and tomorrow and my email since yesterday.\n" +
      "Give me one short brief: meetings with anything I should prepare, clashes or double bookings, emails that need a reply today, and anything I promised someone that is now due.\n" +
      "Draft replies for the urgent emails but never send them; I'll check each one.",
  },
  {
    name: "Support Triage",
    avatar: "drop",
    color: "#2a9d8f",
    when: "A few times a day",
    instructions:
      "Read new customer messages in my support inbox.\n" +
      "Sort each one: urgent (something is broken or someone is upset), question, feature request, or spam.\n" +
      "For questions you can answer from earlier replies, draft an answer. List the urgent ones first with one line each.\n" +
      "Never send a reply, refund or promise without my yes.",
  },
  {
    name: "Bookkeeper",
    avatar: "square",
    color: "#52796f",
    when: "Mondays",
    instructions:
      "Every Monday, collect last week's receipts and invoices from my email and files.\n" +
      "Put each one in a spreadsheet row: date, who, what for, amount, currency, and whether it's paid.\n" +
      "Point out anything that looks like a duplicate, an unusual amount, or an invoice that is overdue. Don't pay or move money.",
  },
  {
    name: "Sales Follow-up",
    avatar: "flower",
    color: "#d97757",
    when: "Weekday afternoons",
    instructions:
      "Find conversations with possible customers where the last message was mine and nobody has answered in five days or more.\n" +
      "For each, draft a short, friendly follow-up that refers to what we last discussed. Keep it under 80 words.\n" +
      "Show me the drafts in a list; never send them without my yes.",
  },
  {
    name: "Recruiter",
    avatar: "cat",
    color: "#6d597a",
    when: "When a role is open",
    instructions:
      "When I give you a role, read the applications that come in for it.\n" +
      "For each applicant, write three lines: relevant experience, what stands out, and what to ask in an interview.\n" +
      "Rank them against what the role needs, and say why. Rank on the role's requirements only.\n" +
      "Don't contact applicants or reject anyone yourself.",
  },
  {
    name: "Researcher",
    avatar: "cloud",
    color: "#b5651d",
    when: "Whenever you ask",
    instructions:
      "Find reliable sources on the topic I give you: official sites, recent news, and well-known publications.\n" +
      "Compare what they say, point out where they disagree, and give me a short summary with a link for every fact.\n" +
      "Say clearly when something is uncertain or out of date.",
  },
  {
    name: "Website Coach",
    avatar: "hexagon",
    color: "#c9a227",
    when: "Once a week",
    instructions:
      "Once a week, look at my website the way someone arriving from a Google search would.\n" +
      "Find pages that load slowly, have a vague title, or don't say in the first lines who they're for.\n" +
      "Suggest the five changes most likely to bring more visitors, most useful first, with the exact new wording for each.\n" +
      "Don't change the website yourself; I'll decide what to use.",
  },
  {
    name: "Social Writer",
    avatar: "clover",
    color: "#a44a3f",
    when: "When you have news",
    instructions:
      "When I give you news, a finished project or a link, draft posts for my social accounts.\n" +
      "Read my earlier posts first and write the way I do. Fit each site's usual length.\n" +
      "Give me two versions of each post to pick from. Never post anything yourself.",
  },
];
