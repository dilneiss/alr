"""Natural, non-leaky primary and paraphrased candidate descriptions for Banking77 and CLINC150.

Every entry provides:
  (primary_en, unseen_paraphrase_en)
Descriptions intentionally express user intent semantics naturally instead of copying
dataset snake_case label identifiers verbatim. All texts are English prose.
"""

BANKING77_DESCRIPTIONS = {
    "Refund_not_showing_up": (
        "Expected money back from a return or merchant has not appeared in the account",
        "Customer awaits an overdue reimbursement that still is absent from statement history",
    ),
    "activate_my_card": (
        "Customer wants to turn on a newly received payment card before first use",
        "User asks how to enable an inactive plastic card that just arrived",
    ),
    "age_limit": (
        "Customer asks about minimum or maximum age rules required to open or use an account",
        "Inquiry regarding youth or age eligibility requirements for financial services",
    ),
    "apple_pay_or_google_pay": (
        "User wants to add or pay with a card through Apple Pay or Google Pay mobile wallets",
        "Inquiry about linking plastic credentials inside a smartphone contactless wallet",
    ),
    "atm_support": (
        "Customer asks where cash machines accept the card or which ATM networks work",
        "Question about automated teller machine compatibility and cash machine availability",
    ),
    "automatic_top_up": (
        "Customer asks to configure or troubleshoot scheduled automatic balance reloads",
        "Setting up recurring auto-replenishment whenever wallet funds fall low",
    ),
    "balance_not_updated_after_bank_transfer": (
        "Money sent by wire or bank transfer has not yet increased the account balance",
        "Expected incoming wire remains missing from the available ledger funds",
    ),
    "balance_not_updated_after_cheque_or_cash_deposit": (
        "Deposited paper cheque or physical cash does not yet appear in available funds",
        "Branch cash or cheque deposit is still unposted in the balance total",
    ),
    "beneficiary_not_allowed": (
        "Attempted recipient account is restricted or blocked from receiving a payout",
        "System refuses a transfer because the target payee is unsupported or disallowed",
    ),
    "cancel_transfer": (
        "Customer wants to stop or abort a submitted money transfer before settlement",
        "Request to halt an outgoing wire or bank payment immediately",
    ),
    "card_about_to_expire": (
        "Current card expiration date is approaching and customer asks about renewal",
        "Inquiry about replacing a card whose validity period ends soon",
    ),
    "card_acceptance": (
        "Question about which merchants, terminals, or countries accept this payment card",
        "Inquiry on where the card can be spent reliably across shops or websites",
    ),
    "card_arrival": (
        "Customer has ordered a card and asks why physical mail delivery has not arrived yet",
        "User reports their newly shipped card has not reached their mailbox",
    ),
    "card_delivery_estimate": (
        "Customer asks how many days shipping takes for a new or replacement card",
        "Question regarding expected courier transit window for a mailed card",
    ),
    "card_linking": (
        "Customer asks how to attach or reconnect a card inside the mobile application",
        "Trouble pairing a physical or existing card credential with the user profile",
    ),
    "card_not_working": (
        "Payment card fails unexpectedly during checkout despite the customer trying to use it",
        "Plastic card malfunctions at terminals or online stores without clear reason",
    ),
    "card_payment_fee_charged": (
        "Unexpected extra fee was added when paying with the card at checkout",
        "Customer disputes an unexpected surcharge attached to a card purchase",
    ),
    "card_payment_not_recognised": (
        "Customer sees an unfamiliar merchant card transaction on the statement they did not authorize",
        "Unrecognized retail purchase appeared in account card activity",
    ),
    "card_payment_wrong_exchange_rate": (
        "Foreign currency card purchase converted at an unfavorable or incorrect rate",
        "Customer reports bad conversion math on a card transaction abroad",
    ),
    "card_swallowed": (
        "Cash machine retained the customer card inside the slot during an ATM visit",
        "ATM captured the plastic card and failed to eject it back",
    ),
    "cash_withdrawal_charge": (
        "Unexpected commission or fee applied after taking out paper cash at an ATM",
        "Customer questions why extra money was deducted for a cash machine withdrawal",
    ),
    "cash_withdrawal_not_recognised": (
        "Unknown ATM cash payout shows up on the ledger that the owner never made",
        "Customer denies making a recorded cash withdrawal appearing on their statement",
    ),
    "change_pin": (
        "Customer wants to update or choose a new personal identification security code",
        "Request to set a replacement four-digit PIN for a payment card",
    ),
    "compromised_card": (
        "Customer suspects card details were exposed, skimmed, or cloned by someone else",
        "Concern about stolen credentials or unauthorized security breach on a card",
    ),
    "contactless_not_working": (
        "Tap-to-pay wireless NFC functionality fails when waving the card near readers",
        "Contactless chip fails at terminals while inserted payments may still work",
    ),
    "country_support": (
        "Question on whether residents of a specific nation are eligible to open accounts",
        "Inquiry about geographic availability across countries or jurisdictions",
    ),
    "declined_card_payment": (
        "Merchant terminal rejected a purchase attempt even though customer tried to pay",
        "Card transaction was refused at point of sale or online checkout",
    ),
    "declined_cash_withdrawal": (
        "ATM machine denied giving cash and rejected the withdrawal attempt",
        "Customer could not dispense bills from an automated teller terminal",
    ),
    "declined_transfer": (
        "Attempted outgoing money transfer was rejected or failed authorization",
        "System turned down sending funds to another bank account",
    ),
    "direct_debit_payment_not_recognised": (
        "Unknown recurring automatic debit or direct mandate appeared without consent",
        "Customer questions an unfamiliar automated bill pull from their balance",
    ),
    "disposable_card_limits": (
        "Question about spending caps or usage count restrictions on single-use cards",
        "Inquiry on quota limits for ephemeral one-time virtual card numbers",
    ),
    "edit_personal_details": (
        "Customer needs to update name, home address, email, or phone profile information",
        "Request to modify stored personal identity or contact records",
    ),
    "exchange_charge": (
        "Customer asks about conversion markups or fees when swapping currencies",
        "Inquiry about extra charges imposed during foreign currency conversion",
    ),
    "exchange_rate": (
        "Customer checks live foreign exchange conversion pricing used by the service",
        "Question asking what currency rate applies before converting funds",
    ),
    "exchange_via_app": (
        "How to convert money between different currency balances inside the mobile app",
        "Instructions for swapping one currency wallet into another within the platform",
    ),
    "extra_charge_on_statement": (
        "Unexplained additional line item or surplus deduction appears on billing statement",
        "Customer notices an unexpected higher amount or mystery fee on their statement",
    ),
    "failed_transfer": (
        "Bank transfer did not complete and returned an error or unsuccessful status",
        "Sending funds to a recipient broke down and could not go through",
    ),
    "fiat_currency_support": (
        "Question about which national government currencies can be held or exchanged",
        "List of supported fiat money denominations inside wallets",
    ),
    "get_disposable_virtual_card": (
        "Customer wants a single-use temporary digital card number for safe checkout",
        "Request to generate a one-off virtual card that expires after a purchase",
    ),
    "get_physical_card": (
        "Customer asks how to request or apply for a tangible plastic debit card",
        "Starting an application to obtain an actual mailed payment card",
    ),
    "getting_spare_card": (
        "User wants to order an additional backup card linked alongside their current one",
        "Request for a secondary extra plastic card for the same account",
    ),
    "getting_virtual_card": (
        "User asks how to create an ongoing digital-only card inside the mobile wallet",
        "Request to obtain a non-physical online card without waiting for post",
    ),
    "lost_or_stolen_card": (
        "Customer misplaced their card or had it stolen and needs immediate protection",
        "Missing or theft report requiring urgent freeze or replacement of plastic card",
    ),
    "lost_or_stolen_phone": (
        "Mobile handset with app access went missing or was taken by someone else",
        "Customer lost their smartphone and wants to secure account login access",
    ),
    "order_physical_card": (
        "User explicitly submits or checks ordering steps to ship a plastic card",
        "Follow-up on placing a delivery request for a mailed debit card",
    ),
    "passcode_forgotten": (
        "Customer cannot remember the app login PIN or password and needs recovery",
        "Locked out after forgetting app access passcode and requesting reset",
    ),
    "pending_card_payment": (
        "Authorized card purchase still shows an unsettled pending state on statement",
        "Merchant transaction remains in authorization hold rather than finalized",
    ),
    "pending_cash_withdrawal": (
        "Recent ATM cash payout still appears unsettled or stuck in pending status",
        "Balance shows a temporary hold for an unfinalized cash machine withdrawal",
    ),
    "pending_top_up": (
        "Added money reload has been submitted but remains in awaiting clearance state",
        "Deposit to wallet balance is still awaiting final settlement",
    ),
    "pending_transfer": (
        "Submitted bank transfer is still in transit and not yet finalized",
        "Money movement remains in processing state awaiting bank settlement",
    ),
    "pin_blocked": (
        "Personal security code was locked out after too many wrong entry attempts",
        "Blocked PIN prevents card validation until customer resets or unlocks it",
    ),
    "receiving_money": (
        "Customer asks how others can send incoming funds or salaries into the account",
        "Requesting bank account routing instructions to receive inbound deposits",
    ),
    "request_refund": (
        "Customer actively asks to initiate a new reimbursement or chargeback claim",
        "User wants to submit a fresh refund request for a disputed or cancelled purchase",
    ),
    "reverted_card_payment?": (
        "Completed or pending card charge automatically rolled back or cancelled itself",
        "Customer wonders why a merchant transaction returned back to available balance",
    ),
    "supported_cards_and_currencies": (
        "Question about compatible funding card networks and currencies for reloading",
        "Asking which external bank cards or currencies work to fund the wallet",
    ),
    "terminate_account": (
        "Customer explicitly asks to permanently shut down and delete their entire banking account",
        "Request to permanently close the profile and end membership completely",
    ),
    "top_up_by_bank_transfer_charge": (
        "Question whether funding the wallet by wire or bank transfer incurs any fees",
        "Customer checks if inbound bank reload transfers carry a surcharge",
    ),
    "top_up_by_card_charge": (
        "Customer asks why a fee was applied when adding balance using another debit or credit card",
        "Inquiry about surcharges on wallet reloads paid with external card",
    ),
    "top_up_by_cash_or_cheque": (
        "Asking whether physical notes or paper cheques can fund the digital balance",
        "Inquiry about reloading an account directly with cash bills or cheque deposit",
    ),
    "top_up_failed": (
        "Attempt to add money to the wallet crashed or returned a failure notice",
        "Funding transaction to reload balance did not go through successfully",
    ),
    "top_up_limits": (
        "Question on minimum or maximum allowed amount when funding an account balance",
        "Inquiry about daily or single-transaction caps for adding money",
    ),
    "top_up_reverted": (
        "Wallet reload was cancelled and bounced back to the original funding source",
        "Deposit funds reversed back out before staying in the wallet",
    ),
    "topping_up_by_card": (
        "Customer asks how to add funds using another Visa or Mastercard debit/credit card",
        "Instructions for reloading wallet balance directly from an external payment card",
    ),
    "transaction_charged_twice": (
        "Single purchase billed the customer twice resulting in a duplicate statement debit",
        "Same payment deducted money two separate times for one order",
    ),
    "transfer_fee_charged": (
        "Unexpected service fee deducted when sending money by bank transfer",
        "Customer questions why an extra surcharge applied to an outbound transfer",
    ),
    "transfer_into_account": (
        "Instructions or status for moving money inward into the wallet balance",
        "Customer wants help loading funds into the account via external transfer",
    ),
    "transfer_not_received_by_recipient": (
        "Sent transfer completed from sender side but payee still has not received funds",
        "Beneficiary complains the wired money never arrived in their destination bank",
    ),
    "transfer_timing": (
        "Customer asks how long bank wires typically take to settle and arrive",
        "Question regarding processing duration and arrival window for money transfers",
    ),
    "unable_to_verify_identity": (
        "Document upload or KYC selfie verification keeps failing with rejection errors",
        "Customer struggles to complete identity verification because checks fail",
    ),
    "verify_my_identity": (
        "Customer wants instructions to submit passport or ID documents for KYC approval",
        "Starting or completing personal identity verification checks inside app",
    ),
    "verify_source_of_funds": (
        "Platform asks customer for proof of income, payslips, or origin of deposited funds",
        "Question about submitting wealth or salary documentation showing money source",
    ),
    "verify_top_up": (
        "Security code or confirmation check needed to approve an external card reload",
        "Customer needs help clearing a verification challenge on a balance top-up",
    ),
    "virtual_card_not_working": (
        "Digital-only online card keeps declining or malfunctioning at internet checkouts",
        "Virtual payment credential refuses to process online transactions",
    ),
    "visa_or_mastercard": (
        "Question asking whether issued cards use the Visa or Mastercard payment network",
        "Inquiry regarding which major card scheme brand backs the account card",
    ),
    "why_verify_identity": (
        "Customer questions why KYC document checks are legally mandatory before full access",
        "Asking the purpose behind requiring photo identification verification",
    ),
    "wrong_amount_of_cash_received": (
        "ATM dispensed fewer bills or a different cash sum than what was charged",
        "Customer received less cash money from the machine than deducted on statement",
    ),
    "wrong_exchange_rate_for_cash_withdrawal": (
        "Foreign ATM withdrawal applied an incorrect currency exchange rate",
        "Customer disputes conversion rate charged when taking cash out abroad",
    ),
}

# Clean natural English descriptions (primary, unseen paraphrase) for all 150 CLINC150 intents.
CLINC150_DESCRIPTIONS = {
    # auto_and_commute
    "current_location": ("Tell the user where they are located right now", "Identify present GPS coordinates or street address"),
    "directions": ("Give step-by-step route instructions to reach a destination", "Navigate or guide the traveler between two places"),
    "distance": ("Calculate how far away a city, place, or address is", "Report mileage or kilometer span to a target destination"),
    "gas": ("Check remaining fuel level in the car tank", "Report how much gasoline stays inside the vehicle"),
    "gas_type": ("Identify required fuel octane grade recommended for the car", "State which kind of petrol or gas the engine takes"),
    "jump_start": ("Explain how to boost a dead car battery using jumper cables", "Instructions for reviving a discharged vehicle battery"),
    "last_maintenance": ("Report the previous date or mileage the vehicle was serviced", "Check historical car inspection or service date"),
    "mpg": ("Check vehicle fuel efficiency miles per gallon statistics", "Report average fuel economy consumption for the car"),
    "oil_change_how": ("Explain procedure and tools required to replace motor oil", "Step-by-step guide for performing a car oil replacement"),
    "oil_change_when": ("Ask when the next engine oil service interval is scheduled", "Check mileage or date due for upcoming motor oil maintenance"),
    "schedule_maintenance": ("Book an upcoming repair or routine checkup appointment for the car", "Reserve a mechanic service slot for vehicle maintenance"),
    "tire_change": ("Explain instructions for replacing a punctured or worn wheel tire", "Steps to swap a flat car tire safely"),
    "tire_pressure": ("Check air PSI pressure inside vehicle tires", "Verify whether wheels are inflated properly"),
    "traffic": ("Report road congestion, accidents, or delays along a route", "Check commute travel flow and highway slowdowns"),
    "uber": ("Summon a rideshare car pickup to a destination", "Request an Uber driver to pick up the passenger"),
    # banking
    "account_blocked": ("Explain why banking login or account access was frozen", "Investigate a locked or suspended bank profile"),
    "balance": ("Check current available money across bank accounts", "Report remaining funds in checking or savings"),
    "bill_balance": ("Check total outstanding dollar sum remaining on a bill", "Report unpaid balance owed on a monthly invoice"),
    "bill_due": ("Find exact calendar deadline date when a bill payment is due", "State when the next invoice payment cutoff arrives"),
    "freeze_account": ("Temporarily lock or halt all activity on a bank account immediately", "Place a protective hold stopping transactions on the account"),
    "interest_rate": ("Report annual interest percentage earned or charged on accounts", "Check savings APY or loan borrowing rate percentage"),
    "min_payment": ("Check lowest mandatory installment payment required on a bill", "Report minimum monthly sum needed to avoid late penalty"),
    "order_checks": ("Request a fresh printed booklet of paper bank cheques", "Place an order for new physical checkbooks"),
    "pay_bill": ("Submit payment from balance to settle a utility or credit bill", "Send money to pay an active invoice right away"),
    "pin_change": ("Update or reset the personal four-digit banking security code", "Modify the numeric PIN used for debit authentication"),
    "report_fraud": ("Alert security about unauthorized theft or suspicious bank activity", "File a fraud report over fraudulent charges"),
    "routing": ("Look up the bank institution routing transit number", "Find numeric ABA routing identifier needed for wires"),
    "spending_history": ("Review summary or totals of past expenses by category or merchant", "Analyze how much money was spent over time"),
    "transactions": ("List recent itemized deposits, purchases, and withdrawals", "Display recent ledger activity entries"),
    "transfer": ("Move money digitally between accounts or external recipients", "Execute an internal or bank-to-bank funds transfer"),
    # credit_cards
    "application_status": ("Check review progress on a submitted credit card request", "Track approval status of a pending card application"),
    "apr": ("Look up annual percentage interest rate charged on a credit card", "Report credit card borrowing interest percentage"),
    "card_declined": ("Investigate why a credit card charge failed authorization", "Diagnose why merchant terminal refused the card"),
    "credit_limit": ("Check maximum borrowing credit line allowed on a card", "Report total spending cap assigned to a credit card"),
    "credit_limit_change": ("Request increasing or lowering a credit card spending ceiling", "Apply to adjust available credit cap upward or downward"),
    "credit_score": ("Retrieve current numerical consumer credit rating", "Report personal FICO or credit bureau score"),
    "damaged_card": ("Request replacement for a cracked, bent, or unreadable card", "Report physically broken plastic card needing reissue"),
    "expiration_date": ("Check month and year when a payment card expires", "Look up validity end date printed on the card"),
    "improve_credit_score": ("Give advice for raising consumer credit rating over time", "Tips to boost creditworthiness score"),
    "international_fees": ("Ask whether card purchases abroad incur foreign transaction surcharges", "Check overseas currency fee policy on credit card"),
    "new_card": ("Apply to open an additional brand new credit card account", "Start process for obtaining another credit card"),
    "redeem_rewards": ("Exchange accumulated points or cashback miles for perks", "Spend earned card reward points"),
    "replacement_card_duration": ("Ask delivery turnaround days when waiting for a replacement card", "Estimate shipping time for a reissued card"),
    "report_lost_card": ("Notify bank that a credit card went missing or was stolen", "Submit lost or stolen report to deactivate missing card"),
    "rewards_balance": ("Check remaining accumulated points, miles, or cashback rewards", "View total unspent loyalty bonus balance"),
    # home
    "calendar": ("Read upcoming scheduled events or appointments from calendar", "List meetings or dates recorded on planner"),
    "calendar_update": ("Add, edit, or delete an appointment on the calendar", "Schedule or modify a date on the event planner"),
    "next_song": ("Skip the current track and start playing the following music song", "Advance media player forward to the next tune"),
    "order": ("Place a purchase order for household supplies or goods", "Buy an item from online shopping cart"),
    "order_status": ("Track shipping and delivery progress for a placed purchase order", "Check where an online package currently stands in transit"),
    "play_music": ("Start audio playback of a song, artist, album, or playlist", "Play requested music track over speakers"),
    "reminder": ("List active personal reminders stored for upcoming tasks", "Check saved alert items user asked to remember"),
    "reminder_update": ("Create, change, or dismiss a scheduled task reminder", "Add or clear an alert note on the reminder list"),
    "shopping_list": ("Read items currently saved on the grocery shopping list", "List products recorded for buying at the store"),
    "shopping_list_update": ("Add new groceries or cross items off the shopping list", "Modify entries inside the store buying checklist"),
    "smart_home": ("Control connected home devices like lights, locks, or thermostat", "Adjust smart house appliance settings"),
    "todo_list": ("Display pending chores or action tasks on the to-do list", "Read tasks saved on personal checklist"),
    "todo_list_update": ("Add, complete, or remove chores on the to-do checklist", "Modify items tracked on action task list"),
    "update_playlist": ("Add or remove songs inside a saved music playlist", "Edit tracks belonging to an audio collection"),
    "what_song": ("Identify title and artist of the music playing right now", "Name the currently playing audio track"),
    # kitchen_and_dining (HELD-OUT G7 UNSEEN DOMAIN)
    "accept_reservations": ("Ask if a dining venue allows booking tables in advance", "Check whether a restaurant takes table bookings"),
    "calories": ("Look up caloric energy count per serving for a food item", "Report how many calories a dish or snack contains"),
    "cancel_reservation": ("Call off or remove an already booked restaurant table", "Cancel a scheduled dining booking"),
    "confirm_reservation": ("Verify whether a booked restaurant table reservation is confirmed", "Check status of an existing dining table booking"),
    "cook_time": ("Report duration required to bake, roast, or prepare a recipe", "Tell how long cooking a dish takes"),
    "food_last": ("Check shelf life duration before stored groceries or leftovers spoil", "Report how long refrigerated or cooked food stays safe"),
    "how_busy": ("Check current crowd wait times or queue levels at a restaurant", "Estimate how packed a dining spot is right now"),
    "ingredient_substitution": ("Suggest alternative replacement ingredients when cooking a recipe", "Recommend what food item swaps cleanly for a missing ingredient"),
    "ingredients_list": ("List all food components required to prepare a specific dish", "Enumerate items needed to cook a meal"),
    "meal_suggestion": ("Recommend ideas for breakfast, lunch, dinner, or snack dishes", "Suggest what meal to eat or cook"),
    "nutrition_info": ("Display fat, protein, sugar, or vitamin content of foods", "Provide nutritional facts summary for a dish"),
    "recipe": ("Provide step-by-step cooking directions to make a dish", "Explain how to prepare and cook a specific meal"),
    "restaurant_reservation": ("Book a dining table for specified guests and time at a restaurant", "Reserve seats at an eatery"),
    "restaurant_reviews": ("Summarize public ratings or diner critiques for a restaurant", "Read customer opinions about a dining place"),
    "restaurant_suggestion": ("Recommend good dining places nearby based on cuisine or price", "Suggest places to eat out"),
    # meta
    "cancel": ("Stop or abort the assistant operation currently running", "Halt and exit current assistant action"),
    "change_accent": ("Switch assistant spoken voice regional accent style", "Select a different regional pronunciation for speech output"),
    "change_ai_name": ("Rename the wake word or personal name of the assistant", "Set a custom identifier name for the AI"),
    "change_language": ("Switch assistant interaction to another human language", "Change spoken or written interface language"),
    "change_speed": ("Speed up or slow down assistant text-to-speech talking pace", "Adjust voice playback rate faster or slower"),
    "change_user_name": ("Update how the assistant addresses the user by name", "Modify saved user nickname or name"),
    "change_volume": ("Turn device audio loudness higher, lower, or muted", "Adjust speaker sound output volume"),
    "maybe": ("Express uncertain or undecided agreement between options", "Indicate unsure non-committal answer"),
    "no": ("Give a negative refusal or decline confirmation to a prompt", "Reject or disagree with the assistant suggestion"),
    "repeat": ("Ask the assistant to speak the previous message once again", "Replay the last response text"),
    "reset_settings": ("Restore assistant preferences back to factory defaults", "Clear custom device configuration back to original state"),
    "sync_device": ("Pair or synchronize data with an external phone or smart device", "Connect and update status across linked gadgets"),
    "user_name": ("Ask the assistant what name it has saved for the speaker", "Confirm user identity name stored on device"),
    "whisper_mode": ("Enable quiet hushed voice mode so responses stay soft", "Switch speech output to whispered low sound"),
    "yes": ("Give affirmative confirmation or consent to proceed", "Accept and approve the assistant prompt"),
    # small_talk
    "are_you_a_bot": ("Ask whether the conversation partner is software or human", "Question assistant artificial vs human nature"),
    "do_you_have_pets": ("Ask if the assistant owns any companion animals", "Small-talk inquiry about pets"),
    "fun_fact": ("Request an entertaining piece of surprising trivia knowledge", "Share a random interesting fact"),
    "goodbye": ("Close conversation politely with a farewell greeting", "Say bye and finish chatting"),
    "greeting": ("Open conversation with hello or friendly salutation", "Initiate greeting exchange"),
    "how_old_are_you": ("Ask the assistant its creation age or years in service", "Inquire how old the conversational agent is"),
    "meaning_of_life": ("Ask philosophical question on the ultimate purpose of existence", "Playful inquiry about life meaning"),
    "tell_joke": ("Ask the assistant to tell a funny humorous joke", "Request comedic entertainment"),
    "thank_you": ("Express gratitude or appreciation after help", "Say thanks politely"),
    "what_are_your_hobbies": ("Ask how the assistant spends leisure free time", "Small-talk question about interests"),
    "what_can_i_ask_you": ("Ask what capabilities or tasks the assistant handles", "Request list of supported skills"),
    "what_is_your_name": ("Ask the personal name identifying the assistant", "Request assistant identity title"),
    "where_are_you_from": ("Ask origin location or birthplace of the assistant", "Small-talk query on geographic origin"),
    "who_do_you_work_for": ("Ask which company or employer runs the assistant", "Identify owner organization behind the AI"),
    "who_made_you": ("Ask which developers or engineers built the assistant", "Inquire about creators of the software"),
    # travel (HELD-OUT G7 UNSEEN DOMAIN)
    "book_flight": ("Search prices and reserve airline tickets for air travel", "Purchase or book plane seats for a trip"),
    "book_hotel": ("Reserve overnight lodging rooms at a hotel or inn", "Book accommodation stay at destination"),
    "car_rental": ("Rent an automobile from an agency during travel", "Reserve a temporary rental vehicle for trip"),
    "carry_on": ("Check airline size, weight, and item restrictions for cabin luggage", "Verify allowed carry-on bag rules for flights"),
    "exchange_rate": ("Convert values or look up currency rates between two countries", "Check foreign money conversion rate before traveling"),
    "flight_status": ("Check whether an airline flight is on time, delayed, or landed", "Verify live departure, arrival, or gate updates for a plane"),
    "international_visa": ("Check whether passport entry visas are required to visit a country", "Verify foreign border visa and entry permit requirements"),
    "lost_luggage": ("Report missing airline suitcases that failed to reach baggage claim", "File trace claim for delayed or lost travel bags"),
    "plug_type": ("Check electric wall outlet socket prong shapes used abroad", "Verify travel power adapter requirements for destination"),
    "timezone": ("Check current local clock zone or hour offset for a city", "Look up time difference in another country"),
    "translate": ("Convert a phrase or word accurately from one language to another", "Provide bilingual wording translation"),
    "travel_alert": ("Check safety advisories, security warnings, or storm alerts abroad", "Verify government hazard warnings for trip destination"),
    "travel_notification": ("Inform the bank of upcoming trip dates so cards keep working abroad", "Register travel itinerary alert to avoid fraud blocks"),
    "travel_suggestion": ("Recommend tourist destinations, sights, or activities for vacation", "Suggest cities or attractions to visit"),
    "vaccines": ("Check recommended or mandatory immunizations before traveling abroad", "Verify health shot requirements for international destination"),
    # utility
    "alarm": ("Set, inspect, or dismiss a wakeup clock alarm", "Schedule or manage audible alarm alerts"),
    "calculator": ("Compute arithmetic sums, ratios, or math expressions", "Evaluate a mathematical calculation"),
    "date": ("Report today's calendar day, month, and year", "State current calendar date"),
    "definition": ("Explain dictionary meaning of an unfamiliar word or term", "Define vocabulary word concept"),
    "find_phone": ("Ring or locate a misplaced mobile smartphone nearby", "Help discover where a lost handset sits"),
    "flip_coin": ("Randomly toss a virtual two-sided coin heads or tails", "Perform coin flip binary chance draw"),
    "make_call": ("Dial a contact or phone number to start voice conversation", "Initiate a telephone call"),
    "measurement_conversion": ("Convert units of weight, volume, length, or temperature", "Translate measurements between metric and imperial units"),
    "roll_dice": ("Simulate rolling random numbered dice", "Generate random die roll value"),
    "share_location": ("Send current geographic coordinates to another contact", "Broadcast present location position"),
    "spelling": ("Spell out letter-by-letter spelling of a word", "Show correct orthography sequence of characters"),
    "text": ("Compose and send an SMS or text message to a contact", "Deliver short written phone message"),
    "time": ("State current clock hour and minutes in local zone", "Tell present time of day"),
    "timer": ("Start, pause, or inspect a countdown kitchen or task timer", "Manage elapsed minute countdown"),
    "weather": ("Report current outdoor temperature, rain forecast, or climate", "Check atmospheric forecast for a place"),
    # work
    "direct_deposit": ("Set up or check automatic paycheck wiring to bank account", "Configure electronic payroll deposit"),
    "income": ("Verify reported salary, earnings, or annual household pay", "Report paycheck income amount"),
    "insurance": ("Check health, dental, or life employee benefit policy details", "Inspect active workplace insurance coverage"),
    "insurance_change": ("Modify benefit tiers, dependents, or enrollment in work insurance", "Update company insurance plan selections"),
    "meeting_schedule": ("Review booked times or attendees for upcoming office meetings", "Check work calendar meeting lineup"),
    "next_holiday": ("Find calendar date of the upcoming public or company holiday", "Ask when the next office day off occurs"),
    "payday": ("Check exact calendar date when the next paycheck arrives", "Verify next payroll distribution date"),
    "pto_balance": ("Check remaining accrued paid time off vacation days", "Verify unused personal or annual leave hours"),
    "pto_request": ("Submit formal request to take paid vacation days off work", "Apply for time-off leave dates"),
    "pto_request_status": ("Check whether manager approved a pending vacation request", "Verify review outcome of submitted leave request"),
    "pto_used": ("Check total paid time off vacation days already taken this year", "Count spent annual leave days"),
    "rollover_401k": ("Transfer retirement 401k savings between employer plans or IRAs", "Move accumulated retirement fund account"),
    "schedule_meeting": ("Set up a new work meeting time slot with colleagues", "Book an office calendar appointment"),
    "taxes": ("Check workplace income tax withholding, brackets, or filing obligations", "Inquire about payroll taxation details"),
    "w2": ("Download or request annual W-2 wage tax statement form", "Obtain year-end employee earnings tax form"),
}

assert len(BANKING77_DESCRIPTIONS) == 77
assert len(CLINC150_DESCRIPTIONS) == 150
