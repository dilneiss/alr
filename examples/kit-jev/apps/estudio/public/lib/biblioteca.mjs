// Option library for the Voice Studio. Every option has:
//   id      → key sent to the Jev
//   rotulo  → short name shown in the X-Ray
//   jev     → the descriptive CRITERION the Jev reads (the "policy" of the choice)
//   ...     → drawing data used by the renderers (never read by the Jev)
// The Jev chooses; the code only looks up the chosen option here. No "word → option" rule exists in the app.

// ------------------------------------------------------------------ understanding
export const SEGMENTOS = [
  ['hamburgueria', 'Burger joint', 'Burger joint or diner: artisan burgers, smash burgers, sandwiches'],
  ['pizzaria', 'Pizzeria', 'Pizzeria: wood-fired pizza, all-you-can-eat or pizza delivery'],
  ['restaurante', 'Restaurant', 'Restaurant or bistro: lunch, dinner, home-style food or signature cuisine'],
  ['cafeteria', 'Coffee shop', 'Coffee shop or bakery: specialty coffee, breads, brunch, afternoon snack'],
  ['confeitaria', 'Pastry shop', 'Pastry shop or sweet shop: cakes, sweets, truffles, party orders'],
  ['saudavel', 'Healthy food', 'Healthy food: fitness meal boxes, vegan, low carb, açaí, natural juices'],
  ['bar', 'Bar and brewery', 'Bar, pub or brewery: draft beer, drinks, snacks, happy hour, live music'],
  ['eventos', 'Events and parties', 'Events and parties: catering, decoration, weddings, kids parties, event planning'],
  ['hospedagem', 'Inn', 'Inn, hotel, hostel or vacation rental; tourism and tours'],
  ['fotografia', 'Photography', 'Photographer or videographer: portraits, weddings, events, filming'],
  ['moda', 'Fashion', 'Clothing, fashion, shoes or accessories store; boutique or online store'],
  ['estetica', 'Aesthetics clinic', 'Aesthetics clinic: facial and body treatments, fillers, laser'],
  ['salao', 'Beauty salon', 'Beauty salon: hair, color, blowout, nails, makeup, eyebrows'],
  ['barbearia', 'Barbershop', 'Barbershop: men haircuts, beard, straight razor, men grooming'],
  ['odontologia', 'Dentistry', 'Dentist or dental clinic: whitening, implants, braces'],
  ['saude', 'Clinic and physiotherapy', 'Medical clinic or physiotherapy: appointments, exams, rehabilitation'],
  ['psicologia', 'Psychology', 'Psychologist or therapist: therapy, mental health, online sessions'],
  ['nutricao', 'Nutrition', 'Nutritionist: diet, weight loss, eating habits'],
  ['academia', 'Gym', 'Gym, crossfit, personal trainer, functional training or martial arts'],
  ['bemestar', 'Yoga, pilates and spa', 'Yoga, pilates, meditation, massage or spa: wellness and relaxation'],
  ['pet', 'Pet shop', 'Pet shop or veterinary: grooming, food, care for dogs and cats'],
  ['consultoria', 'B2B consulting', 'Business consulting (B2B): management, processes, sales, strategy'],
  ['contabilidade', 'Accounting', 'Accounting: taxes, company registration, small business, payroll'],
  ['advocacia', 'Law firm', 'Lawyer or law firm: labor, family, business law'],
  ['marketing', 'Marketing agency', 'Digital marketing agency, social media, design, paid traffic'],
  ['tecnologia', 'Technology', 'Technology: software, apps, systems, SaaS, IT support'],
  ['idiomas', 'Language school', 'Language school: English or Spanish for children, teens and adults'],
  ['cursos', 'Courses and mentoring', 'Courses, mentoring or online products; tutoring and exam prep'],
  ['imobiliaria', 'Real estate', 'Real estate agency or broker: buying, selling and renting property'],
  ['arquitetura', 'Architecture', 'Architecture and interior design: home and space projects'],
  ['reformas', 'Renovations', 'Construction and renovations: masonry, painting, electrical, plumbing, carpentry'],
  ['oficina', 'Auto repair shop', 'Auto repair shop, auto center, body shop or car detailing'],
  ['outro', 'Other business', 'Another kind of business that does not fit any option above'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const PERSONALIDADES = [
  ['rebelde', 'Rebellious', 'Rebellious and bold: attitude, rock, irreverent, no fuss'],
  ['sofisticada', 'Sophisticated', 'Sophisticated and elegant: premium, refined, upscale, discreet'],
  ['acolhedora', 'Welcoming', 'Welcoming and family-like: warm, neighborhood, close and caring'],
  ['divertida', 'Fun', 'Fun and cheerful: humorous, colorful, light and young'],
  ['natural', 'Natural', 'Natural and conscious: healthy, organic, sustainable, calm'],
  ['especialista', 'Expert', 'Expert and reliable: technical, serious, precise, professional'],
  ['moderna', 'Modern', 'Modern and minimalist: clean, contemporary, digital, direct'],
  ['tradicional', 'Traditional', 'Traditional and artisanal: classic, with history, handmade'],
  ['energetica', 'Energetic', 'Energetic and motivating: intense, sporty, challenging'],
  ['delicada', 'Delicate', 'Delicate and romantic: soft, affectionate, sensitive'],
  ['ludica', 'Playful', 'Playful and childlike: cute, creative, made for children'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const PUBLICOS = [
  ['jovens', 'Young people', 'Young people and college students, ages 18 to 30', 'for the crowd'],
  ['familias', 'Families', 'Families with children', 'for the whole family'],
  ['casais', 'Couples', 'Couples: date nights, special dates', 'for couples'],
  ['mulheres', 'Women', 'Adult women who take care of themselves', 'for women who care for themselves'],
  ['homens', 'Men', 'Adult men', 'for men'],
  ['empresas', 'Companies (B2B)', 'Companies, managers and business owners (B2B)', 'for companies that want to grow'],
  ['criancas', 'Children', 'Children and the parents who decide for them', 'for children (and their parents)'],
  ['tutores', 'Pet owners', 'Dog and cat owners', 'for pet lovers'],
  ['premium', 'High income', 'High-income, demanding customers', 'for those who demand the best'],
  ['maduros', '50+', 'Mature people, 50+ and seniors', 'for people 50+'],
  ['geral', 'General audience', 'General neighborhood audience, all ages', 'for everyone'],
].map(([id, rotulo, jev, para]) => ({ id, rotulo, jev, para }));

export const OBJETIVOS = [
  ['vender_online', 'Sell online', 'Sell over the internet: online store, online purchase'],
  ['delivery', 'Delivery', 'Take delivery orders on WhatsApp or through an app'],
  ['agendar', 'Bookings', 'Get people to book a time, appointment or class'],
  ['orcamento', 'Quotes', 'Receive quote requests'],
  ['leads', 'Capture contacts', 'Capture interested contacts to sell later'],
  ['visitar', 'Store visits', 'Get people to visit the store or the physical space'],
  ['redes', 'Followers', 'Gain followers and become known on social media'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const CANAIS = [
  ['whatsapp', 'WhatsApp', 'WhatsApp'],
  ['instagram', 'Instagram', 'Instagram and social media'],
  ['site', 'Website / online store', 'Website or online store'],
  ['apps', 'Delivery apps', 'Delivery apps'],
  ['telefone', 'Phone', 'Phone'],
  ['presencial', 'In person', 'In person: counter, store, office or practice'],
  ['linkedin', 'LinkedIn / email', 'LinkedIn or email, contact with companies'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const PRECO = [
  'Budget: low price, promotions, the cheapest in the region',
  'Affordable: good value for money',
  'Mid-range: fair price for good quality',
  'High: premium, above average',
  'Luxury: exclusive, high-end, bespoke',
];
export const PRECO_ROT = ['budget', 'affordable', 'mid-range', 'premium', 'luxury'];
export const PRECO_FATOR = [0.72, 0.86, 1, 1.35, 1.9];

export const MATURIDADE = [
  'About to open or just starting now',
  'Open for a short time, less than a year',
  'A few years in business',
  'Established, with many loyal customers',
  'Traditional, with decades of history',
];
export const MATURIDADE_ROT = ['starting', 'new', 'a few years', 'established', 'traditional'];
export const MATURIDADE_ANOS = [0, 1, 4, 10, 28];

export const ANGULOS = [
  ['qualidade', 'Quality', 'Quality of the product or service: ingredients, materials, care'],
  ['rapidez', 'Speed', 'Speed: fast delivery or service'],
  ['preco', 'Price', 'Fair price, promotions, value for money'],
  ['experiencia', 'Experience', 'Experience: atmosphere, mood, a memorable time'],
  ['exclusividade', 'Exclusivity', 'Exclusivity: sophistication, something unique and signature'],
  ['conveniencia', 'Convenience', 'Convenience: easy to order, buy or book'],
  ['confianca', 'Trust', 'Trust: credibility, reviews, proven experience'],
  ['resultado', 'Results', 'Results: the transformation or benefit the person feels'],
  ['comunidade', 'Community', 'Community: close relationship, belonging, neighborhood'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

// ------------------------------------------------------------------ site
export const HEROS = [
  ['split', 'Text + illustration', 'Text on the left and a large illustration on the right: classic, clear, shows the product'],
  ['central', 'Centered impact', 'Huge centered title over a strong color background: impact, attitude, promotion'],
  ['cinema', 'Cinematic', 'Full-screen dark canvas with dramatic art and text on top: nighttime, rock, striking'],
  ['editorial', 'Editorial', 'Magazine style: large serif title, lots of white space, thin lines: elegant and premium'],
  ['cartoes', 'Floating cards', 'Title with floating highlight cards (rating, deadline, price): dynamic and modern'],
  ['minimal', 'Minimalist', 'Minimalist: lots of empty space, short title and one button: clean, technical, serious'],
  ['ludico', 'Playful', 'Colorful shapes, bubbles and stickers, rounded corners: cheerful, childlike, fun'],
  ['formulario', 'With a form', 'Title on the left and a contact form on the right: B2B, quotes, lead capture'],
  ['mosaico', 'Showcase mosaic', 'Mosaic of colorful blocks with products and badges: showcase, store, visual menu'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const TITULOS = [
  ['atitude', 'No fuss. All attitude.', 'Bold, irreverent, rock, no fuss'],
  ['volume', 'Turn it up: what was missing just arrived.', 'Loud and festive, rock, night, energy'],
  ['regras', 'Breaking the rules since day one.', 'Rebellious and disruptive, young'],
  ['detalhes', 'The details make all the difference.', 'Elegant, premium, refined'],
  ['lembrada', 'An experience made to be remembered.', 'Sophisticated, special occasions, couples'],
  ['raro', 'For those who appreciate what is rare.', 'Luxury, exclusivity, high-end'],
  ['casa', 'Made with care, like home.', 'Welcoming, home-style, family'],
  ['bairro', 'The neighborhood favorite spot.', 'Neighborhood, close, community'],
  ['cuidado', 'Real care, the way you deserve.', 'Attentive and human: health, beauty, services'],
  ['feliz', 'Shall we make your day happier?', 'Fun, cheerful, light'],
  ['sorrir', 'You smile just looking at it.', 'Cute and colorful: sweets, pets, children'],
  ['natureza', 'The way nature made it.', 'Natural, organic, healthy'],
  ['leveza', 'More lightness for your everyday.', 'Wellness, calm, balance'],
  ['confiar', 'Results you can trust.', 'Technical, serious, reliable, expert'],
  ['especialistas', 'Experts in what really matters.', 'Authority and experience: B2B, health, services'],
  ['solucao', 'The right solution, without the hassle.', 'Direct and practical: services and companies'],
  ['simples', 'Simple. Fast. Your way.', 'Modern, practical, digital'],
  ['futuro', 'The future of your business starts now.', 'Innovation, technology, business growth'],
  ['tradicao', 'Tradition that crosses generations.', 'Traditional, classic, with history'],
  ['artesanal', 'Handmade, the right way.', 'Artisanal, care, handmade'],
  ['nivel', 'Your next level starts here.', 'Motivating, sporty, overcoming'],
  ['energia', 'More energy for what matters.', 'Energetic, vitality, drive'],
  ['delicadeza', 'Delicacy in every detail.', 'Delicate, romantic, affectionate'],
  ['versao', 'Your best version, every day.', 'Self-esteem, beauty, personal transformation'],
  ['brincando', 'Learning through play is much more fun.', 'Childlike and educational, playful'],
  ['aventuras', 'Big adventures for little explorers.', 'Childlike, creative, adventure'],
  ['transformacao', 'The transformation you were looking for.', 'Visible results, before and after'],
  ['tempo', 'Save time for what really matters.', 'Convenience, saving time'],
  ['vontade', 'Feeling like it? We will handle it.', 'Desire and impulse: food, delivery, shopping'],
  ['saudade', 'A flavor that makes you nostalgic.', 'Memorable food, comforting cuisine'],
].map(([id, texto, jev]) => ({ id, rotulo: texto, texto, jev: `“${texto}” — ${jev}` }));

export const CTAS = [
  ['pedir_whats', 'Order on WhatsApp', 'Direct order on WhatsApp', 'whats'],
  ['pedir_delivery', 'Order delivery', 'Order by delivery or app', 'moto'],
  ['comprar', 'Buy now', 'Immediate purchase in an online store', 'sacola'],
  ['agendar', 'Book a time', 'Book a time or service', 'calendario'],
  ['avaliacao', 'Book a free assessment', 'First visit or free assessment', 'calendario'],
  ['orcamento', 'Request a quote', 'Quote request: services, construction, projects', 'doc'],
  ['especialista', 'Talk to an expert', 'Consultative conversation: companies and complex services', 'whats'],
  ['reservar', 'Book a table', 'Table reservation at a restaurant or bar', 'calendario'],
  ['aula', 'Book a trial class', 'Free trial class: schools, gyms, studios', 'calendario'],
  ['visitar', 'Get directions', 'Visit the store or the physical space', 'pin'],
  ['seguir', 'Follow on Instagram', 'Follow the brand on social media', 'insta'],
  ['material', 'Download the free guide', 'Free material in exchange for the contact', 'doc'],
  ['cardapio', 'See the menu', 'See the full menu or catalog', 'doc'],
].map(([id, rotulo, jev, ic]) => ({ id, rotulo, texto: rotulo, jev: `“${rotulo}” — ${jev}`, ic }));

export const ESTILOS_IMG = [
  ['flat', 'Colorful flat', 'Colorful flat illustration, simple solid shapes'],
  ['linha', 'Fine line', 'Fine, elegant line art, minimalist and sophisticated'],
  ['vidro', 'Glass and glow', 'Gradients, glow and frosted glass: technological and modern'],
  ['geometrico', 'Geometric', 'Geometric color blocks, Bauhaus style: striking and organized'],
  ['retro', 'Retro', 'Retro: sunbursts, halftone dots and vintage badges, rock and nostalgia'],
  ['organico', 'Organic', 'Organic: leaves, soft curves and blobs, natural and calm'],
  ['adesivo', 'Stickers', 'Playful stickers and doodles scattered around: playful and young'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const DENSIDADE = [
  'Lots of white space, very little information, minimalist',
  'Airy, only the essentials',
  'Balanced',
  'Plenty of information and sections',
  'Dense, full of offers and details, retail style',
];
export const DENSIDADE_ROT = ['minimal', 'airy', 'balanced', 'full', 'dense'];

export const BOTOES = [
  ['pilula', 'Pill', 'Fully rounded pill: friendly and modern'],
  ['suave', 'Soft corners', 'Slightly rounded corners: professional and neutral'],
  ['reto', 'Square', 'Square corners: serious, editorial, sophisticated'],
  ['contorno', 'Outline', 'Outline only, discreet and elegant'],
  ['bloco', 'Block with shadow', 'Block with an offset hard shadow: retro, brutalist, bold'],
  ['gradiente', 'Gradient', 'Shiny gradient: technological and eye-catching'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const CANTOS = [
  ['retos', 'Square', 'Square corners, blocky shapes: serious, editorial, architectural'],
  ['suaves', 'Soft', 'Slightly rounded corners: balanced and professional'],
  ['redondos', 'Very round', 'Very rounded corners: friendly, cute, fun'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const TEXTURAS = [
  ['nenhuma', 'Smooth', 'Smooth, clean background'],
  ['grao', 'Grain', 'Paper or film grain: artisanal, vintage, signature'],
  ['pontos', 'Dotted', 'Subtle dot pattern: modern, graphic'],
  ['linhas', 'Fine lines', 'Fine grid lines: technical, architectural, organized'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const SECOES = [
  ['cardapio', 'Menu / catalog', 'a menu or product catalog with prices (food, store, products)'],
  ['servicos', 'Services', 'a list of services or treatments offered'],
  ['planos', 'Plans and packages', 'plans, packages or monthly subscriptions with prices side by side'],
  ['como_funciona', 'How it works', 'a step-by-step of how the service works, in 3 steps'],
  ['agendamento', 'Online booking', 'an online booking calendar with available times'],
  ['delivery', 'Delivery', 'a delivery section: delivery area, time and ordering options'],
  ['depoimentos', 'Testimonials', 'customer testimonials'],
  ['antes_depois', 'Before and after', 'a before and after of a visible transformation (beauty, hair, renovation, car)'],
  ['equipe', 'Team', 'the team or professional introduction'],
  ['sobre', 'Our story', 'the brand story / about us'],
  ['galeria', 'Gallery', 'a photo gallery of the space, products or work done'],
  ['numeros', 'Numbers', 'numbers and achievements (customers served, years, rating)'],
  ['clientes', 'Client logos', 'client company logos (B2B social proof)'],
  ['faq', 'FAQ', 'frequently asked questions'],
  ['localizacao', 'Address and map', 'address, map and opening hours of a physical location'],
  ['lead', 'Contact capture', 'a form to leave a contact in exchange for a coupon or free material'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const SELOS = [
  ['nota', 'Rating ⭐', 'the customer review rating (stars)'],
  ['prazo', 'Deadline', 'speed: delivery or service time'],
  ['tradicao', 'Years in business', 'how long the business has existed (“since…”)'],
  ['garantia', 'Guarantee', 'a guarantee or trust badge'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

// ------------------------------------------------------------------ brand
// Palettes: bg (background), surf (surface), ink (text), muted, pri, sec, acc.
export const PALETAS = [
  ['rock', 'Night rock', 'Black, red and white with a rock feel: attitude, night, concert', { bg: '#0f0f10', surf: '#1b1b1d', ink: '#f4efe6', muted: '#a39e96', pri: '#e0271b', sec: '#f4efe6', acc: '#f2b705' }],
  ['terra', 'Terracotta and mustard', 'Warm earth tones (terracotta, mustard, cream): rustic and artisanal', { bg: '#f7efe3', surf: '#efe1cd', ink: '#3a2718', muted: '#7a6352', pri: '#c4552b', sec: '#d9a11b', acc: '#6b3f24' }],
  ['italiano', 'Italian trattoria', 'Tomato red, basil green and cream: Italian trattoria, pizza, pasta, tradition', { bg: '#fbf6ec', surf: '#f2e7d3', ink: '#2b1d14', muted: '#75655a', pri: '#c8321f', sec: '#2f7d4a', acc: '#e9b949' }],
  ['nude', 'Nude and gold', 'Nude, rosé and gold: delicate, feminine and premium (beauty, aesthetics)', { bg: '#fbf5f2', surf: '#f3e5de', ink: '#3b2b2a', muted: '#8a7470', pri: '#b8895a', sec: '#e7c9bd', acc: '#7a4f48' }],
  ['luxo', 'Black and gold', 'Black and gold: luxury, exclusive, nighttime and sophisticated', { bg: '#0c0b0a', surf: '#181613', ink: '#f3ede2', muted: '#a39a8c', pri: '#c9a55c', sec: '#8f7444', acc: '#efe2c4' }],
  ['vinho', 'Wine and cream', 'Wine, cream and discreet gold: elegant, dining, wine, couples', { bg: '#f7f0e8', surf: '#efe2d4', ink: '#2c1a1e', muted: '#7c6668', pri: '#6e1c2e', sec: '#c29d5f', acc: '#a8485a' }],
  ['salvia', 'Sage and wood', 'Sage green, cream and wood: natural, calm, organic, wellness', { bg: '#f3f1e7', surf: '#e5e5d4', ink: '#273327', muted: '#66705f', pri: '#6f8a63', sec: '#c7b08b', acc: '#3f5a3a' }],
  ['menta', 'Fresh mint', 'Mint green, white and a touch of coral: fresh, light, healthy, nutrition', { bg: '#f5fdf9', surf: '#dff5ea', ink: '#11382c', muted: '#50705f', pri: '#13a574', sec: '#ff8f70', acc: '#9ae3c3' }],
  ['tropical', 'Tropical', 'Leaf green, orange and pink: tropical, Brazilian, vibrant, beach and açaí', { bg: '#fff9ef', surf: '#fdebd3', ink: '#173029', muted: '#5b6d66', pri: '#0e8a5f', sec: '#ff8a3d', acc: '#ff5c8a' }],
  ['cafe', 'Coffee and caramel', 'Coffee brown, cream and caramel: cozy, coffee shop, bakery', { bg: '#f6eee3', surf: '#ecdecb', ink: '#3b2620', muted: '#7d665a', pri: '#6f4a35', sec: '#d49a5c', acc: '#9c6b3f' }],
  ['pastel', 'Sweet pastel', 'Pastel tones (lilac, peach, mint): soft, sweet, pastry shop, delicate', { bg: '#fdf8fb', surf: '#f4e8f3', ink: '#4a3a52', muted: '#8c7c93', pri: '#9a6bd6', sec: '#ffcfb3', acc: '#8fd6b6' }],
  ['candy', 'Toy colors', 'Bright, cheerful colors (pink, yellow, blue): childlike, fun, playful', { bg: '#fffaf0', surf: '#fff0cf', ink: '#2b2d42', muted: '#6b6f86', pri: '#ff4f8b', sec: '#ffc83d', acc: '#36b8f0' }],
  ['clinico', 'Clinical blue', 'Light blue and white: clean, hygienic, health, dentistry, clinic', { bg: '#f7fbff', surf: '#e6f1fc', ink: '#0b2540', muted: '#54708e', pri: '#2477d6', sec: '#7fd0f5', acc: '#19b39a' }],
  ['lavanda', 'Calm lavender', 'Lavender and blue-gray: calm, welcoming, therapy, psychology', { bg: '#f8f7fc', surf: '#eceaf7', ink: '#2c2944', muted: '#6d6a86', pri: '#6c5fc7', sec: '#b8b0ea', acc: '#e7a3b8' }],
  ['corporativo', 'Corporate blue', 'Navy, white and light blue: trust, corporate, B2B, finance', { bg: '#ffffff', surf: '#eff4fb', ink: '#0f1f3a', muted: '#5b6b85', pri: '#1d3b8b', sec: '#0ea5e9', acc: '#f5b301' }],
  ['noite', 'Night blue and gold', 'Night blue with gold: sober, premium, law, finance, consulting', { bg: '#0c1726', surf: '#14243b', ink: '#eef2f7', muted: '#9aa8bb', pri: '#c9a66b', sec: '#2c4a70', acc: '#e8d5ae' }],
  ['floresta', 'Classic green', 'Dark green and ivory: traditional, sober, trustworthy, classic', { bg: '#f7f5ee', surf: '#ebe8dc', ink: '#1e2b24', muted: '#5e6b63', pri: '#1f4d3a', sec: '#b89b5e', acc: '#7a9a7e' }],
  ['neon', 'Neon graphite', 'Dark graphite with neon green: technology, innovation, games, futuristic', { bg: '#0b0f14', surf: '#141b24', ink: '#e8f0f5', muted: '#8b9bab', pri: '#3bf08a', sec: '#22d3ee', acc: '#a78bfa' }],
  ['criativo', 'Creative purple', 'Vibrant purple and yellow: creative, young, agency, digital marketing', { bg: '#faf7ff', surf: '#efe7ff', ink: '#1d1033', muted: '#625a78', pri: '#6d28d9', sec: '#fbbf24', acc: '#ec4899' }],
  ['coral', 'Petrol and coral', 'Petrol blue with coral: modern, creative, modern health, young', { bg: '#f5fafa', surf: '#e1efef', ink: '#0f2e33', muted: '#52696c', pri: '#0f5f68', sec: '#ff7a59', acc: '#f4c95d' }],
  ['energia', 'Energy orange', 'Vibrant orange and black: energy, sports, intensity, gym', { bg: '#101010', surf: '#1c1c1c', ink: '#fafafa', muted: '#a3a3a3', pri: '#ff6b13', sec: '#ffd23f', acc: '#ff9a4d' }],
  ['amarelo', 'Yellow and black', 'Strong yellow and black: eye-catching, popular, promotions, construction, repair shop', { bg: '#fffdf3', surf: '#fff2bf', ink: '#141414', muted: '#5a5a4a', pri: '#ffcc00', sec: '#141414', acc: '#e8491d' }],
  ['pink', 'Night pink', 'Pink and black: bold, fashion, young beauty, night', { bg: '#0e0a0d', surf: '#1c1219', ink: '#fbeef5', muted: '#b394a6', pri: '#ff2e88', sec: '#ffd1e6', acc: '#9b5cff' }],
  ['mediterraneo', 'Mediterranean', 'Cobalt blue, white and lemon yellow: fresh, summer, beach, inn', { bg: '#fbfbf7', surf: '#e9effb', ink: '#13233f', muted: '#56627a', pri: '#1f4fd1', sec: '#f5d547', acc: '#37a3d9' }],
  ['retro', '70s retro', 'Burnt orange, mustard and brown: 70s retro, vintage, cool', { bg: '#f4e9d3', surf: '#eadab9', ink: '#3a2616', muted: '#7a634b', pri: '#cf5a1e', sec: '#e3a72f', acc: '#7a3e12' }],
  ['mono', 'Black and white', 'Minimalist black and white: modern, architecture, photography, conceptual fashion', { bg: '#ffffff', surf: '#f1f1f1', ink: '#111111', muted: '#6b6b6b', pri: '#111111', sec: '#bdbdbd', acc: '#8a8a8a' }],
].map(([id, rotulo, jev, c]) => ({ id, rotulo, jev: `${rotulo}: ${jev}`, c }));

// Font pairs. System stacks + 20 embedded free families (public/fonts/, declared in fontFaceCSS).
export const FONTES = [
  // studio's own fonts (OFL, in /fonts): the look is the same on any computer or phone
  ['didone', 'Magazine didone', 'High-contrast didone serif, fashion magazine style + thin sans: luxury, sophistication, premium aesthetics, weddings',
    { disp: '"Bodoni Moda", "Bodoni 72", Didot, Georgia, serif', dw: 500, body: 'Jost, "Avenir Next", "Segoe UI", sans-serif', logo: '"Bodoni Moda", "Bodoni 72", Didot, Georgia, serif', lw: 500, tr: '0', lt: '0.06em', caixa: false, nome: 'Bodoni Moda + Jost', emb: ['bodoni', 'jost'] }],
  ['editorial', 'Editorial serif', 'Modern editorial serif with a charming italic + clean sans: elegant and contemporary, signature cuisine, architecture',
    { disp: '"Instrument Serif", "Iowan Old Style", Georgia, serif', dw: 400, body: 'Outfit, "Avenir Next", "Segoe UI", sans-serif', logo: '"Instrument Serif", "Iowan Old Style", Georgia, serif', lw: 400, tr: '-0.01em', lt: '0.01em', caixa: false, nome: 'Instrument Serif + Outfit', emb: ['instrument', 'outfit'], ital: true }],
  ['poster', 'Condensed poster', 'Heavy condensed uppercase, concert poster style: rock, sports, energy, promotions',
    { disp: 'Anton, Impact, "Arial Narrow Bold", sans-serif', dw: 400, body: 'Archivo, "Helvetica Neue", Arial, sans-serif', logo: 'Anton, Impact, "Arial Narrow Bold", sans-serif', lw: 400, tr: '0.01em', lt: '0.04em', caixa: true, nome: 'Anton + Archivo', emb: ['anton', 'archivo'] }],
  ['geometrica', 'Modern geometric', 'Modern, clean geometric: technology, startups, architecture, contemporary brands',
    { disp: 'Outfit, Futura, "Century Gothic", sans-serif', dw: 700, body: 'Outfit, "Avenir Next", "Segoe UI", sans-serif', logo: 'Outfit, Futura, "Century Gothic", sans-serif', lw: 700, tr: '-0.02em', lt: '0.02em', caixa: false, nome: 'Outfit', emb: ['outfit'] }],
  ['tecnica', 'Technical grotesque', 'Technical grotesque with monospaced details: technology, data, software, digital agencies',
    { disp: '"Space Grotesk", "Helvetica Neue", Arial, sans-serif', dw: 700, body: '"Space Grotesk", "Helvetica Neue", Arial, sans-serif', logo: '"Space Grotesk", "Helvetica Neue", Arial, sans-serif', lw: 700, tr: '-0.02em', lt: '0', caixa: false, nome: 'Space Grotesk + Space Mono', emb: ['space', 'spacemono'], mono: true }],
  ['humanista', 'Welcoming humanist', 'Soft, welcoming humanist: health, clinics, psychology, education, families',
    { disp: 'Figtree, "Avenir Next", "Segoe UI", sans-serif', dw: 700, body: 'Figtree, "Avenir Next", "Segoe UI", sans-serif', logo: 'Figtree, "Avenir Next", "Segoe UI", sans-serif', lw: 700, tr: '-0.01em', lt: '0.02em', caixa: false, nome: 'Figtree', emb: ['figtree'] }],
  ['arredondada', 'Cute rounded', 'Rounded and cute, toy-like: childlike, pets, sweets, fun',
    { disp: 'Nunito, "Arial Rounded MT Bold", "Trebuchet MS", sans-serif', dw: 800, body: 'Nunito, "Segoe UI", "Trebuchet MS", sans-serif', logo: 'Nunito, "Arial Rounded MT Bold", "Trebuchet MS", sans-serif', lw: 900, tr: '-0.01em', lt: '0.01em', caixa: false, nome: 'Nunito', emb: ['nunito'] }],
  ['script', 'Handmade script', 'Handmade script + warm serif: pastry shop, coffee, artisanal, affectionate, romantic',
    { disp: 'Fraunces, "Iowan Old Style", Georgia, serif', dw: 700, body: 'Jost, "Avenir Next", "Segoe UI", sans-serif', logo: '"Dancing Script", SignPainter, "Snell Roundhand", cursive', lw: 700, tr: '0', lt: '0', caixa: false, nome: 'Dancing Script + Fraunces', emb: ['dancing', 'fraunces', 'jost'], scriptLogo: true }],
  ['slab', 'Sign slab', 'Robust sign slab serif: workshop, construction, brewery, barbecue, rustic',
    { disp: '"Zilla Slab", Rockwell, "Roboto Slab", serif', dw: 700, body: 'Figtree, "Segoe UI", sans-serif', logo: '"Zilla Slab", Rockwell, "Roboto Slab", serif', lw: 700, tr: '0', lt: '0.03em', caixa: false, nome: 'Zilla Slab + Figtree', emb: ['zilla', 'figtree'] }],
  ['vintage', 'Vintage sign', 'Vintage sign in wide small caps + typewriter: classic barbershop, tradition, retro',
    { disp: 'Cinzel, Copperplate, Georgia, serif', dw: 700, body: '"Courier Prime", "Courier New", monospace', logo: 'Cinzel, Copperplate, Georgia, serif', lw: 700, tr: '0.04em', lt: '0.1em', caixa: true, nome: 'Cinzel + Courier Prime', emb: ['cinzel', 'courier'], typewriter: true }],
  ['classica', 'Classic serif', 'Classic book serif: tradition, trust, law, accounting, medical practices',
    { disp: '"Crimson Pro", "Iowan Old Style", Georgia, serif', dw: 700, body: '"Crimson Pro", Charter, Georgia, serif', logo: '"Crimson Pro", "Iowan Old Style", Georgia, serif', lw: 700, tr: '-0.005em', lt: '0.04em', caixa: false, nome: 'Crimson Pro', emb: ['crimson'] }],
  ['spa', 'Sensorial light', 'Soft-contrast sans, light and sensorial: spa, natural cosmetics, wellness, yoga',
    { disp: 'Marcellus, Optima, Candara, serif', dw: 400, body: 'Jost, Optima, "Segoe UI", sans-serif', logo: 'Marcellus, Optima, Candara, serif', lw: 400, tr: '0.01em', lt: '0.12em', caixa: true, nome: 'Marcellus + Jost', emb: ['marcellus', 'jost'] }],
  ['grotesca', 'Swiss grotesque', 'Neutral Swiss-style grotesque, strong and direct: corporate, consulting, B2B, real estate',
    { disp: 'Archivo, "Helvetica Neue", Arial, sans-serif', dw: 800, body: 'Archivo, "Helvetica Neue", Arial, sans-serif', logo: 'Archivo, "Helvetica Neue", Arial, sans-serif', lw: 800, tr: '-0.035em', lt: '-0.01em', caixa: false, nome: 'Archivo', emb: ['archivo'] }],
  ['brutalista', 'Brutalist mono', 'Raw brutalist monospace, with a visible grid: creative studio, urban fashion, gallery, technology with attitude',
    { disp: '"Space Mono", "Courier New", monospace', dw: 700, body: 'Archivo, "Helvetica Neue", Arial, sans-serif', logo: '"Space Mono", "Courier New", monospace', lw: 700, tr: '-0.02em', lt: '0.02em', caixa: true, nome: 'Space Mono + Archivo', emb: ['spacemono', 'archivo'], mono: true }],
  ['retro', '70s retro', 'Rounded retro display, 70s sign feel: diner, ice cream shop, surf, games, nostalgic fun',
    { disp: 'Righteous, "Arial Rounded MT Bold", sans-serif', dw: 400, body: 'Figtree, "Segoe UI", sans-serif', logo: 'Righteous, "Arial Rounded MT Bold", sans-serif', lw: 400, tr: '0', lt: '0.02em', caixa: false, nome: 'Righteous + Figtree', emb: ['righteous', 'figtree'] }],
  ['artistica', 'Expressive artistic', 'Expressive, wide and bold sans: design studio, signature architecture, conceptual fashion, gallery, young artistic brand',
    { disp: 'Syne, "Helvetica Neue", Arial, sans-serif', dw: 800, body: 'Jost, "Segoe UI", sans-serif', logo: 'Syne, "Helvetica Neue", Arial, sans-serif', lw: 800, tr: '-0.02em', lt: '0', caixa: false, nome: 'Syne + Jost', emb: ['syne', 'jost'] }],
  ['manuscrita', 'Casual handwriting', 'Casual handwriting, note-like: neighborhood coffee shop, stationery, private lessons, affectionate and relaxed brand',
    { disp: 'Caveat, "Segoe Print", cursive', dw: 700, body: 'Nunito, "Segoe UI", sans-serif', logo: 'Caveat, "Segoe Print", cursive', lw: 700, tr: '0', lt: '0', caixa: false, nome: 'Caveat + Nunito', emb: ['caveat', 'nunito'], scriptLogo: true }],
].map(([id, rotulo, jev, f]) => ({ id, rotulo, jev: `${rotulo}: ${jev}`, f }));

export const FORMAS = [
  ['circulo', 'Circle', 'Filled circle: friendly, universal'],
  ['quadrado', 'Rounded square', 'Rounded-corner square, app-icon style: modern, digital'],
  ['hexagono', 'Hexagon', 'Hexagon: technical, structured, engineering, honeycomb'],
  ['escudo', 'Shield', 'Shield or crest: tradition, protection, club, classic barbershop'],
  ['selo', 'Circular badge', 'Circular double-ring badge, stamp style: artisanal, vintage, brewery, coffee'],
  ['folha', 'Organic shape', 'Organic leaf or drop shape: natural, soft, wellness'],
  ['nenhuma', 'No frame', 'No frame: just the loose icon, minimalist'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const DISPOSICOES = [
  ['horizontal', 'Horizontal', 'Symbol on the left and name beside it: classic and versatile'],
  ['empilhado', 'Stacked', 'Symbol on top and name below, centered: balanced, institutional'],
  ['emblema', 'Emblem', 'Circular emblem with the name written around it: vintage, artisanal, club'],
  ['monograma', 'Monogram', 'Monogram with the initials inside the shape + name beside it: elegant, personal, liberal professional'],
  ['assinatura', 'Signature', 'Large name like a signature, with a small highlight symbol: modern or signature brand'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const ESTILOS_LOGO = [
  ['classico', 'Classic', 'Classic: symbol in a simple frame with the name beside it; use only when none of the other styles clearly matches the brand personality'],
  ['palavra', 'Wordmark only', 'Wordmark only (typographic logo), large and elegant, with a color dot: minimalist, editorial, premium, modern'],
  ['bloco', 'Solid block', 'Solid color block with a knocked-out symbol and a strong name beside it: direct, modern, delivery, retail, services'],
  ['carimbo', 'Artisanal stamp', 'Circular stamp or badge with worn ink texture, arched name and little stars: artisanal, vintage, brewery, coffee, barbershop, rock'],
  ['monograma', 'Luxury monogram', 'Luxury monogram: initials inside a thin diamond and the name widely spaced below: sophisticated, jewelry, fashion, premium clinic, law'],
  ['bauhaus', 'Bauhaus geometric', 'Geometric composition of circle, quarter circle and colored square, Bauhaus style: creative, architecture, art school, bold'],
  ['poster', 'Stacked poster', 'Name stacked in huge letters, poster style, with a color band and a round badge: energy, rock, sports, gym, events'],
  ['manuscrito', 'Handwritten', 'Name written by hand in cursive with a brush underline: pastry shop, coffee, artisanal, affectionate, romantic'],
  ['app', 'App icon', 'App icon with a gradient and a clean name beside it: technology, startup, app, fintech, digital'],
  ['organico', 'Organic', 'Organic leaf or blob shape with the symbol and a soft name: natural, wellness, plants, organic, spa'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const CAIXAS = [
  ['alta', 'UPPERCASE', 'Name in spaced UPPERCASE: strong, classic, imposing'],
  ['titulo', 'Title Case', 'Name in Title Case: balanced and natural'],
  ['baixa', 'lowercase', 'name in lowercase: modern, light, relaxed'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const SLOGANS = [
  ['memoria', 'A flavor that becomes a memory.', 'Memorable, comforting food'],
  ['alma', 'Made with soul.', 'Artisanal and authentic'],
  ['seu_dia', 'Our way, for your day.', 'Relaxed and close'],
  ['qualidade', 'Quality you can feel.', 'Quality and care'],
  ['cuidado', 'Care that transforms.', 'Health, beauty and wellness'],
  ['simples', 'Simply that.', 'Modern, practical, minimalist'],
  ['paixao', 'Passion in every detail.', 'Dedication and care'],
  ['confianca', 'Trust that delivers results.', 'Professional services and companies'],
  ['crescer', 'Intelligence that helps you grow.', 'Consulting, technology, B2B'],
  ['bem_estar', 'Real well-being.', 'Health, wellness, calm'],
  ['tradicao', 'Tradition and flavor, always.', 'Traditional, with history'],
  ['volume', 'High volume, high flavor.', 'Rock, attitude, striking food'],
  ['arte', 'Art, craft and care.', 'Signature and technical work'],
  ['sua_casa', 'This is your home.', 'Welcoming, family-like'],
  ['merece', 'Because you deserve the best.', 'Premium and attentive'],
  ['energia', 'Energy that moves you.', 'Sports, energy, drive'],
  ['beleza', 'Beauty that is yours.', 'Beauty, self-esteem'],
  ['aventura', 'Learning is an adventure.', 'Education, children'],
  ['durar', 'Made to last.', 'Construction, repair shop, durable products'],
  ['gostoso', 'Fast, easy and delicious.', 'Delivery, convenience, food'],
  ['precisao', 'Precision in every detail.', 'Technical, health, engineering'],
  ['parceria', 'More than a service, a partnership.', 'Relationships with companies'],
  ['natural', 'Natural as it should be.', 'Natural, organic, healthy'],
  ['classico', 'Classic never goes out of style.', 'Classic, elegant, timeless'],
  ['momentos', 'Small details, big moments.', 'Delicate, parties, special occasions'],
  ['lar', 'Where you feel at home.', 'Lodging, real estate, welcoming'],
].map(([id, texto, jev]) => ({ id, rotulo: texto, texto, jev: `“${texto}” — ${jev}` }));

// ------------------------------------------------------------------ Instagram carousels (3 carousels, 6 slides each)
// Each carousel has a role (attract, sell, relate). The Jev chooses the format, the cover (hook), the differentiator,
// the colors, the item, the caption and the call of each one; and ONE visual style for the whole series (the feed stays cohesive).
export const PAPEIS_POST = [
  { n: 1, id: 'atrair', rotulo: 'introduction', jev: 'introduction carousel, to attract new followers', fmts: ['manifesto', 'motivos', 'apresentacao', 'historia'] },
  { n: 2, id: 'vender', rotulo: 'sales', jev: 'sales carousel, to generate orders, bookings or quotes', fmts: ['vitrine', 'oferta', 'passo_a_passo', 'comparativo'] },
  { n: 3, id: 'relacionar', rotulo: 'relationship', jev: 'relationship carousel, to build trust, engagement and saves', fmts: ['perguntas', 'depoimentos', 'bastidores', 'antes_depois', 'dica'] },
];

export const FORMATOS = Object.fromEntries([
  ['manifesto', 'Manifesto', 'Brand manifesto: one strong sentence per slide, telling what the brand believes in'],
  ['motivos', 'Reasons', 'Reasons to choose the brand, one per slide, with a big number and proof at the end'],
  ['apresentacao', 'Introduction', 'Full introduction: who we are, what we do, how it works and numbers'],
  ['historia', 'Our story', 'The brand story as a timeline: how it started, behind the scenes, team and today'],
  ['vitrine', 'Showcase', 'Product or service showcase: one per slide, with description and price'],
  ['oferta', 'Offer', 'Offer with urgency: the promotion, what is included, how to get it and the deadline'],
  ['passo_a_passo', 'Step by step', 'How to buy, order or book in 3 simple steps, with the call at the end'],
  ['comparativo', 'Comparison', 'The usual way × our way, side by side, slide by slide'],
  ['perguntas', 'FAQ', 'Frequently asked questions answered, one per slide: clears doubts and objections'],
  ['depoimentos', 'Testimonials', 'Customer testimonials with stars and average rating: social proof'],
  ['bastidores', 'Behind the scenes', 'Behind the scenes: a day in the routine, the process and the team that makes it happen'],
  ['antes_depois', 'Before and after', 'Before and after of the transformation, with the result and a testimonial'],
  ['dica', 'Tip worth saving', 'Educational content worth saving: one tip explained in parts'],
].map(([id, rotulo, jev]) => [id, { id, rotulo, jev }]));

export const ESTILOS_CAR = [
  ['editorial', 'Magazine editorial', 'Magazine editorial: large serif, thin rules, elegant numbering and plenty of white space'],
  ['impacto', 'Impact poster', 'Impact poster: giant type, flat color, strong contrast and bold crops'],
  ['minimal', 'Swiss minimalist', 'Swiss minimalist: rigid grid, left aligned, no ornaments, only type and color'],
  ['colagem', 'Fun collage', 'Fun collage: stickers, cut-out shapes, hand-drawn arrows and a slight rotation'],
  ['luxo', 'Discreet luxury', 'Discreet luxury: deep or cream background, fine gold details, widely spaced letters'],
  ['tech', 'Data and precision', 'Data and precision: technical grid, big numbers, charts and line icons'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

// Covers (hooks) with placeholders. {x} = placeholder; {em_cidade} disappears when there is no city.
export const GANCHOS = [
  // role 1 — attract
  ['chegou', 1, '{nome} has arrived{em_cidade}!', 'Announces the arrival or opening, with excitement', ['apresentacao']],
  ['prazer', 1, 'Nice to meet you: {nome}.', 'Friendly, direct introduction of the brand', ['apresentacao', 'manifesto']],
  ['conheca', 1, 'Meet {nome} in 6 slides', 'Invitation to meet the whole brand', ['apresentacao', 'historia']],
  ['nao_e_so', 1, 'It is not just {produto}. It is an experience.', 'Provocative contrast: it goes beyond the product', ['manifesto']],
  ['compromisso', 1, 'Our commitment: {ang}.', 'Brand manifesto and commitment', ['manifesto']],
  ['acreditamos', 1, 'What we believe in', 'Manifesto: brand values, one per slide', ['manifesto']],
  ['segredo', 1, 'The secret? {Ang}.', 'Reveals the differentiator and builds curiosity', ['manifesto', 'historia']],
  ['motivos', 1, '3 reasons to choose {nome}', 'List of reasons, informative and direct', ['motivos']],
  ['por_que', 1, 'Why do so many people come back?', 'Curiosity: explains what makes customers return', ['motivos', 'manifesto']],
  ['comecou', 1, 'How it all began', 'Storytelling: the origin of the brand', ['historia']],
  ['por_tras', 1, 'Behind every detail', 'Shows the behind the scenes and the process', ['historia']],
  ['feito_para', 1, 'Made {para_publico}.', 'Speaks directly to the target audience', ['manifesto', 'motivos']],
  ['diferente', 1, 'Things are different here.', 'Bold, short positioning', ['manifesto', 'motivos']],
  // role 2 — sell
  ['so_hoje', 2, 'Today only: {oferta_curta}!', 'Urgency: an offer that ends today', ['oferta']],
  ['primeira', 2, 'First time? Get {oferta_curta}', 'Welcome offer for new customers', ['oferta']],
  ['ultima', 2, 'Last call: {oferta_curta}', 'Strong urgency, end of promotion', ['oferta']],
  ['preco', 2, '{item} for {preco}', 'Highlights the price of a product', ['vitrine', 'oferta']],
  ['vontade', 2, 'Feeling like it? Swipe.', 'Desire and impulse: food, delivery, products', ['vitrine']],
  ['completo', 2, 'Our {itens_lower}, slide by slide', 'Shows the full catalog or menu', ['vitrine']],
  ['vale', 2, 'Worth every cent: {item}', 'Value for money of one item', ['vitrine']],
  ['agenda', 2, 'Booking open for {mes}', 'Announces available times to book', ['passo_a_passo', 'oferta']],
  ['vagas', 2, 'Last slots of the week', 'Scarcity of times or slots', ['oferta', 'passo_a_passo']],
  ['como', 2, 'How to order in 3 steps', 'Explains the path of the purchase or booking', ['passo_a_passo']],
  ['orcamento', 2, 'Free quote in 24 hours', 'Invites people to request a quote: services and companies', ['passo_a_passo', 'oferta']],
  ['minutos', 2, 'Your order in minutes', 'Speed of delivery or service', ['passo_a_passo', 'vitrine']],
  ['comum', 2, 'The usual way × the {nome} way', 'Side-by-side comparison with the usual way', ['comparativo']],
  ['ganha', 2, 'Everything you get with {nome}', 'Benefits compared, to convince', ['comparativo', 'vitrine']],
  // role 3 — relate
  ['dizem', 3, 'What people say about us', 'Customer testimonial, social proof', ['depoimentos']],
  ['volta', 3, 'Whoever knows us comes back.', 'Short, confident social proof', ['depoimentos']],
  ['obrigado', 3, '{num_v} {num_r}. Thank you!', 'Gratitude with an achievement number', ['depoimentos']],
  ['duvidas', 3, 'Your questions, answered', 'Frequently asked questions, clears doubts', ['perguntas']],
  ['mito', 3, 'Myth or fact?', 'Debunks myths of the segment, educational', ['perguntas', 'dica']],
  ['sabia', 3, 'Did you know?', 'Educational curiosity', ['dica', 'perguntas']],
  ['dica', 3, 'Quick tip: {dica_t}', 'Useful content: a practical tip', ['dica']],
  ['erro', 3, 'The mistake almost everyone makes', 'Warns about a common mistake, educational', ['dica']],
  ['salve', 3, 'Save this post for later', 'Content worth saving, very useful', ['dica']],
  ['rotina', 3, 'A day in our routine', 'Behind the scenes of everyday life', ['bastidores']],
  ['equipe', 3, 'The people who make it happen', 'Introduces the team and humanizes the brand', ['bastidores']],
  ['antes', 3, 'Before and after', 'Shows the transformation', ['antes_depois']],
  ['transforma', 3, 'The difference one detail makes', 'Transformation focused on the detail', ['antes_depois', 'bastidores']],
].map(([id, papel, texto, jev, fmts]) => ({ id, papel, texto, rotulo: texto, jev, fmts }));

export const FUNDOS = [
  ['solido', 'Solid color', 'Flat brand color, strong and direct'],
  ['gradiente', 'Gradient', 'Gradient between the brand colors, vibrant'],
  ['escuro', 'Dark', 'Dark, dramatic background, with a color highlight'],
  ['claro', 'Light paper', 'Light paper background, editorial and clean'],
  ['padrao', 'Icon pattern', 'Repeating pattern with the brand icon, fun'],
  ['cena', 'Illustration', 'Large product illustration filling the post'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const PAPEIS_ITEM = [
  ['carro_chefe', 'Bestseller', 'The best-selling product or service, the flagship', 0],
  ['premium', 'Premium', 'The premium, more sophisticated product or service', 1],
  ['entrada', 'Most affordable', 'The most affordable entry product or service', 2],
  ['novidade', 'New arrival', 'The novelty, the launch', 3],
].map(([id, rotulo, jev, i]) => ({ id, rotulo, jev, i }));

export const LEGENDAS = [
  ['curta', 'Short and direct', 'Short and direct, one sentence and the call'],
  ['historia', 'Story', 'Tells a short story about the brand'],
  ['lista', 'List with emojis', 'List of benefits with bullet points'],
  ['pergunta', 'Question', 'Ends with a question to drive comments'],
  ['urgencia', 'Urgency', 'Urgency and a limited-time offer'],
  ['educativa', 'Educational', 'Educational, teaches something useful'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const CTAS_POST = [
  ['bio', 'Link in bio', 'Link in bio', '🔗'],
  ['direct', 'Message us', 'Message us on direct', '💬'],
  ['whats', 'Order on WhatsApp', 'Order or talk on WhatsApp', '📲'],
  ['comenta', 'Comment below', 'Comment on the post', '👇'],
  ['salva', 'Save it so you do not forget', 'Save the post', '📌'],
  ['marca', 'Tag someone who needs this', 'Tag friends', '👥'],
  ['agenda', 'Book through the link in bio', 'Book through the link in bio', '📅'],
].map(([id, rotulo, jev, e]) => ({ id, rotulo, texto: rotulo, jev: `“${rotulo}” — ${jev}`, e }));

// ------------------------------------------------------------------ offer and emojis (apply to everything)
export const OFERTAS = [
  ['cupom10', '10% coupon', '10% off the first purchase', '10% OFF', '10% off the first purchase'],
  ['frete', 'Free delivery', 'Free delivery on the first order', 'free delivery', 'free delivery on the first order'],
  ['avaliacao', 'Free assessment', 'First assessment or consultation free', 'free assessment', 'the first assessment is on us'],
  ['aula', 'Free class', 'Free trial class', 'free class', 'a free trial class'],
  ['diagnostico', 'Free diagnosis', 'Free diagnosis or 30-minute conversation', 'free diagnosis', 'a free 30-minute diagnosis'],
  ['brinde', 'Free gift', 'Gift or treat on the first visit', 'gift on the 1st visit', 'a special treat on the first visit'],
  ['pacote', 'Package discount', 'Discount when booking a package of sessions or months', '15% off the package', '15% off when booking a package'],
  ['sobremesa', 'Free dessert', 'Dessert or drink on the house', 'free dessert', 'the dessert on us with the first order'],
  ['nenhuma', 'No offer', 'No offer, just great service', '', ''],
].map(([id, rotulo, jev, curta, frase]) => ({ id, rotulo, jev, curta, frase }));

export const EMOJIS = ['No emojis: sober and formal', 'Few emojis, just one or two', 'Moderate emojis', 'Many emojis, very relaxed'];
export const EMOJIS_ROT = ['none', 'few', 'moderate', 'many'];


// ------------------------------------------------------------------ marketing email: master template + signature
export const TIPOS_EMAIL = [
  ['boas_vindas', 'Welcome', 'Welcome for whoever just joined the list, with the first-purchase offer'],
  ['newsletter', 'Monthly newsletter', 'Monthly newsletter with news, highlights, a tip and behind the scenes'],
  ['promocao', 'Promotion', 'Promotion email: the offer, the items and the deadline, with urgency'],
  ['lancamento', 'Launch', 'Launch of a new product or service, first hand'],
  ['reengajamento', 'Re-engagement', 'Re-engagement: “we miss you”, for customers who disappeared'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

// Subjects with placeholders; tipos = where they make sense (the Jev chooses by reading the text)
export const ASSUNTOS = [
  ['presente', '{nome}: your welcome gift {e1:🎁}', ['boas_vindas'], 'Welcome with a gift, warm'],
  ['primeiro', 'The first time, you get {oferta_curta}', ['boas_vindas', 'promocao'], 'Direct first-purchase or first-visit offer'],
  ['feliz', 'So glad to have you here {e1:💛}', ['boas_vindas'], 'Affectionate welcome, no offer'],
  ['mes', 'What happened in {mes} around here {e1:✨}', ['newsletter'], 'Light, close newsletter'],
  ['bastidores', 'Behind the scenes, a tip and news for {mes}', ['newsletter'], 'Complete, informative newsletter'],
  ['dica', '{dica_t} (and more news)', ['newsletter'], 'Newsletter driven by useful content'],
  ['so_hoje', 'Today only: {oferta_curta} {e1:⏰}', ['promocao'], 'One-day promotion with urgency'],
  ['ultimas', 'Last hours to get {oferta_curta}', ['promocao', 'reengajamento'], 'Strong urgency, end of promotion'],
  ['item', '{item0} for {preco0}. This week only.', ['promocao'], 'Promotion of an item with a price'],
  ['chegou', 'It is here: {item3} {e1:🚀}', ['lancamento'], 'Direct, excited launch'],
  ['primeira_mao', 'First hand for you: {item3}', ['lancamento'], 'Exclusive launch for the list'],
  ['saudade', 'It has been a while {e1:🥺}', ['reengajamento'], 'Caring re-engagement'],
  ['volta', 'Coming back? {oferta_curta} is waiting for you', ['reengajamento'], 'Re-engagement with an offer'],
].map(([id, texto, tipos, jev]) => ({ id, texto, rotulo: texto, tipos, jev: `“${texto}” — ${jev}` }));

export const CABECALHOS_EMAIL = [
  ['faixa', 'Color band', 'Logo centered in a band with the brand color: strong and recognizable'],
  ['menu', 'Logo and menu', 'Logo on the left and links on the right, like a website: organized, retail'],
  ['central', 'Large logo', 'Large logo centered on a light background: elegant, editorial'],
  ['fino', 'Thin bar', 'Thin, discreet bar with the symbol and the name: minimalist, personal'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const HEROS_EMAIL = [
  ['ilustracao', 'Illustration + title', 'Large product illustration with a title and button: warm showcase'],
  ['tipografico', 'Giant title', 'Type only: a huge title, one sentence and the button: modern and direct'],
  ['cupom', 'Highlighted coupon', 'Cut-out coupon with the code and the offer highlighted: promotion'],
  ['produto', 'Product in a card', 'A product in a card, with description and price: launch or showcase'],
  ['carta', 'Personal letter', 'Short letter signed by someone on the team: close and human'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const BLOCOS_EMAIL = [
  ['produtos', 'Product grid', 'a grid with products or services and prices'],
  ['depoimento', 'Testimonial', 'a customer testimonial with stars'],
  ['passos', 'How it works', 'a band with the 3 steps of how to buy, order or book'],
  ['dica', 'Useful tip', 'a content block with a useful tip'],
  ['numeros', 'Numbers', 'a band with proof numbers (customers, rating, deadline)'],
  ['prazo', 'Offer deadline', 'an offer deadline notice, with a countdown'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const CTAS_EMAIL = [
  ['pedido', 'Place my order', 'Place an order or make a purchase'],
  ['agendar', 'Book my time', 'Book a time, appointment, class or visit'],
  ['desconto', 'I want my discount', 'Redeem the offer or coupon'],
  ['catalogo', 'See the {itens_lower}', 'See the menu, catalog or services'],
  ['conversar', 'Talk to the team', 'Talk to the team, ask questions or request a quote'],
  ['conhecer', 'See what is new', 'See the news or the launch'],
].map(([id, texto, jev]) => ({ id, texto, rotulo: texto, jev: `“${texto}” — ${jev}` }));

export const ASSINATURAS = [
  ['classica', 'Classic', 'Classic: symbol on the left, vertical rule and the details on the right: professional, versatile'],
  ['empilhada', 'Stacked', 'Stacked: logo on top, name and contacts below, centered: brand in the spotlight'],
  ['banner', 'With banner', 'Details on the left and a promotional banner below: retail, promotions, events'],
  ['minimal', 'Minimalist', 'Minimalist: text only, name in the brand color and contacts on one line: discreet, premium'],
  ['cartao', 'Card', 'Card with a soft background, border and the monogram: welcoming, creative'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const BANNERS_ASS = [
  ['oferta', 'Offer', 'the welcome offer'],
  ['slogan', 'Slogan', 'the brand slogan'],
  ['avaliacao', 'Rating', 'the rating and the number of customers (social proof)'],
  ['agenda', 'Booking open', 'an invitation to book or order'],
  ['nenhum', 'No banner', 'no banner: details only'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev: `Signature banner with ${jev}` }));

// ------------------------------------------------------------------ display ads (IAB banner kit)
export const CONCEITOS_AD = [
  ['oferta', 'Offer', 'First-purchase offer or discount'],
  ['produto', 'Featured product', 'A featured product or service, with a price'],
  ['marca', 'Brand', 'Brand recall: slogan and personality'],
  ['prova', 'Social proof', 'Social proof: rating, customers served, testimonial'],
  ['urgencia', 'Urgency', 'Urgency: last slots, today only, last hours'],
  ['local', 'Near you', 'Local business: near you, in your city'],
  ['novidade', 'New', 'Launch or novelty'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const TITULOS_AD = [
  ['oferta1', 'First time: {oferta_curta}', ['oferta'], 'Clear first-purchase or first-visit offer'],
  ['oferta2', 'Get {oferta_curta} today', ['oferta', 'urgencia'], 'Offer with mild urgency'],
  ['produto1', '{item0} for {preco0}', ['produto'], 'Product and price, directly'],
  ['produto2', 'Feeling like {produto}?', ['produto', 'marca'], 'Desire and impulse'],
  ['produto3', '{Ang}.', ['produto', 'marca'], 'The differentiator in one sentence'],
  ['marca1', '{slogan}', ['marca'], 'The brand slogan'],
  ['marca2', 'It is not just {produto}. It is an experience.', ['marca'], 'Provocative contrast'],
  ['prova1', '{num_v} {num_r}', ['prova'], 'Achievement number as proof'],
  ['prova2', 'Whoever knows us comes back.', ['prova', 'marca'], 'Short social proof'],
  ['urg1', 'Last slots of the week', ['urgencia'], 'Scarcity of slots or times'],
  ['urg2', 'Today only: {oferta_curta}', ['urgencia', 'oferta'], 'One-day urgency'],
  ['local1', '{Cat} right near you{em_cidade}', ['local'], 'Proximity, neighborhood business'],
  ['novo1', 'New: {item3}', ['novidade'], 'Announces the launch'],
].map(([id, texto, conceitos, jev]) => ({ id, texto, rotulo: texto, conceitos, jev: `“${texto}” — ${jev}` }));

export const ESTILOS_AD = [
  ['produto', 'Featured product', 'Large product illustration with a shadow, price on a tag: retail, food'],
  ['tipografico', 'Typographic', 'Type only, giant and colorful: modern, bold, services'],
  ['split', 'Split', 'Half color with the text, half illustration: balanced, professional'],
  ['cupom', 'Coupon', 'Cut-out coupon with the code and the offer: promotion'],
  ['premium', 'Dark premium', 'Deep background, soft glow and fine details: premium, nighttime, luxury'],
  ['depoimento', 'Testimonial', 'Testimonial card with stars and rating: trust'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const CTAS_AD = [
  ['peca', 'Order now', 'Order now (delivery, purchase)'],
  ['agende', 'Book now', 'Book a time or visit'],
  ['compre', 'Buy now', 'Buy online'],
  ['desconto', 'I want the discount', 'Redeem the offer'],
  ['saiba', 'Learn more', 'Get to know the brand or service'],
  ['fale', 'Talk to us', 'Talk, request a quote'],
  ['ver', 'See the {itens_lower}', 'See the menu, catalog or services'],
].map(([id, texto, jev]) => ({ id, texto, rotulo: texto, jev: `“${texto}” — ${jev}` }));

export const SELOS_AD = [
  ['frete', 'Free delivery', 'Free delivery badge'],
  ['nota', 'High rating', 'Badge with the average customer rating'],
  ['novo', 'New', 'New arrival badge'],
  ['hoje', 'Today only', '“Today only” urgency badge'],
  ['garantia', 'Guarantee', 'Guarantee or satisfaction badge'],
  ['nenhum', 'No badge', 'No badge'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

export const ANIMACOES_AD = [
  ['sequencia', '3-frame sequence', 'Three frames in sequence: hook, product or offer, call'],
  ['revelar', 'Reveal', 'The title reveals itself word by word and the product enters the scene'],
  ['pulso', 'Pulsing button', 'Static piece with the button pulsing slightly to draw the click'],
  ['estatico', 'Static', 'Static piece, no animation: sober'],
].map(([id, rotulo, jev]) => ({ id, rotulo, jev }));

// ------------------------------------------------------------------ cities (LITERAL extraction from the speech)
export const CIDADES = [
  ['São Paulo', 'SP', 11, 'in'], ['Rio de Janeiro', 'RJ', 21, 'in'], ['Belo Horizonte', 'MG', 31, 'in'], ['Brasília', 'DF', 61, 'in'],
  ['Salvador', 'BA', 71, 'in'], ['Fortaleza', 'CE', 85, 'in'], ['Curitiba', 'PR', 41, 'in'], ['Manaus', 'AM', 92, 'in'],
  ['Recife', 'PE', 81, 'in'], ['Porto Alegre', 'RS', 51, 'in'], ['Belém', 'PA', 91, 'in'], ['Goiânia', 'GO', 62, 'in'],
  ['Guarulhos', 'SP', 11, 'in'], ['Campinas', 'SP', 19, 'in'], ['São Luís', 'MA', 98, 'in'], ['Maceió', 'AL', 82, 'in'],
  ['Natal', 'RN', 84, 'in'], ['Teresina', 'PI', 86, 'in'], ['João Pessoa', 'PB', 83, 'in'], ['Campo Grande', 'MS', 67, 'in'],
  ['Cuiabá', 'MT', 65, 'in'], ['Florianópolis', 'SC', 48, 'in'], ['Vitória', 'ES', 27, 'in'], ['Aracaju', 'SE', 79, 'in'],
  ['Porto Velho', 'RO', 69, 'in'], ['Macapá', 'AP', 96, 'in'], ['Boa Vista', 'RR', 95, 'in'], ['Rio Branco', 'AC', 68, 'in'],
  ['Palmas', 'TO', 63, 'in'], ['Santos', 'SP', 13, 'in'], ['São Bernardo do Campo', 'SP', 11, 'in'], ['Santo André', 'SP', 11, 'in'],
  ['Osasco', 'SP', 11, 'in'], ['Sorocaba', 'SP', 15, 'in'], ['Ribeirão Preto', 'SP', 16, 'in'], ['São José dos Campos', 'SP', 12, 'in'],
  ['Jundiaí', 'SP', 11, 'in'], ['Piracicaba', 'SP', 19, 'in'], ['Bauru', 'SP', 14, 'in'], ['São José do Rio Preto', 'SP', 17, 'in'],
  ['Niterói', 'RJ', 21, 'in'], ['Duque de Caxias', 'RJ', 21, 'in'], ['Nova Iguaçu', 'RJ', 21, 'in'], ['Petrópolis', 'RJ', 24, 'in'],
  ['Juiz de Fora', 'MG', 32, 'in'], ['Uberlândia', 'MG', 34, 'in'], ['Contagem', 'MG', 31, 'in'], ['Montes Claros', 'MG', 38, 'in'],
  ['Londrina', 'PR', 43, 'in'], ['Maringá', 'PR', 44, 'in'], ['Ponta Grossa', 'PR', 42, 'in'], ['Cascavel', 'PR', 45, 'in'], ['Foz do Iguaçu', 'PR', 45, 'in'],
  ['Joinville', 'SC', 47, 'in'], ['Blumenau', 'SC', 47, 'in'], ['Balneário Camboriú', 'SC', 47, 'in'], ['Chapecó', 'SC', 49, 'in'],
  ['Caxias do Sul', 'RS', 54, 'in'], ['Pelotas', 'RS', 53, 'in'], ['Canoas', 'RS', 51, 'in'], ['Santa Maria', 'RS', 55, 'in'], ['Gramado', 'RS', 54, 'in'],
  ['Feira de Santana', 'BA', 75, 'in'], ['Vitória da Conquista', 'BA', 77, 'in'], ['Ilhéus', 'BA', 73, 'in'], ['Porto Seguro', 'BA', 73, 'in'],
  ['Caruaru', 'PE', 81, 'in'], ['Olinda', 'PE', 81, 'in'], ['Petrolina', 'PE', 87, 'in'], ['Jaboatão dos Guararapes', 'PE', 81, 'in'],
  ['Campina Grande', 'PB', 83, 'in'], ['Mossoró', 'RN', 84, 'in'], ['Juazeiro do Norte', 'CE', 88, 'in'], ['Sobral', 'CE', 88, 'in'],
  ['Anápolis', 'GO', 62, 'in'], ['Aparecida de Goiânia', 'GO', 62, 'in'], ['Uberaba', 'MG', 34, 'in'], ['Ipatinga', 'MG', 31, 'in'],
  ['Vila Velha', 'ES', 27, 'in'], ['Serra', 'ES', 27, 'in'], ['Cariacica', 'ES', 27, 'in'], ['Imperatriz', 'MA', 99, 'in'],
  ['Santarém', 'PA', 93, 'in'], ['Ananindeua', 'PA', 91, 'in'], ['Dourados', 'MS', 67, 'in'], ['Rondonópolis', 'MT', 66, 'in'],
  ['Arapiraca', 'AL', 82, 'in'], ['Paraty', 'RJ', 24, 'in'], ['Búzios', 'RJ', 22, 'in'], ['Cabo Frio', 'RJ', 22, 'in'],
  ['Ubatuba', 'SP', 12, 'in'], ['Campos do Jordão', 'SP', 12, 'in'], ['Bonito', 'MS', 67, 'in'], ['Jericoacoara', 'CE', 88, 'in'],
  ['Fernando de Noronha', 'PE', 81, 'in'], ['Tiradentes', 'MG', 32, 'in'], ['Ouro Preto', 'MG', 31, 'in'], ['Pipa', 'RN', 84, 'in'],
].map(([nome, uf, ddd, prep]) => ({ nome, uf, ddd, prep }));

export const MESES = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
