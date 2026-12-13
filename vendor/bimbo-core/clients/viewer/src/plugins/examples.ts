import { language } from '../i18n';
import { Kind, type Plugin } from './definition';

const label = (ru: string, en: string) => (language === 'ru' ? ru : en);

export const examples: Plugin[] = [
  {
    id: 'sample-areas',
    title: label('Площади помещений', 'Room areas'),
    description: label(
      'Фильтр по площади и этажу. Нажмите на строку, чтобы найти комнату в модели.',
      'Filter rooms by area. Click any result to locate the room.',
    ),
    fields: [
      { id: 'min', label: label('От, м²', 'Minimum, m²'), type: Kind.Number, min: 0, default: 0 },
      {
        id: 'max',
        label: label('До, м²', 'Maximum, m²'),
        type: Kind.Range,
        min: 1,
        max: 150,
        step: 1,
        default: 65,
      },
      { id: 'level', label: label('Только текущий этаж', 'Current storey only'), type: Kind.Check },
    ],
    actions: [
      {
        id: 'analyze',
        label: label('Рассчитать площади', 'Calculate areas'),
        code: `
const { rooms } = await bim.report('coordination');
const found = rooms.filter(r => r.areaM2 >= values.min && r.areaM2 <= values.max &&
  (!values.level || r.storeyId === bim.storey?.id)).sort((a,b) => b.areaM2 - a.areaM2);
const total = found.reduce((sum, r) => sum + r.areaM2, 0);
return {
  metrics: [
    {label:'${label('Помещений', 'Rooms')}',value:found.length},
    {label:'${label('Площадь', 'Area')}',value:total.toFixed(2)+' ${label('м²', 'm²')}'}
  ],
  rows:found.slice(0,200).map(r=>({id:r.id,label:r.name,value:r.areaM2.toFixed(2)+' ${label('м²', 'm²')}'}))
};`.trim(),
      },
    ],
  },
  {
    id: 'sample-height',
    title: label('Высота стены', 'Wall height'),
    description: label(
      'Выберите стену и задайте изменение высоты в метрах.',
      'Pick a wall and set the height change in metres.',
    ),
    fields: [
      { id: 'wall', label: label('Стена', 'Wall'), type: Kind.Entity },
      {
        id: 'delta',
        label: label('Изменение, м', 'Change, m'),
        type: Kind.Number,
        step: 0.05,
        default: 0.15,
      },
    ],
    actions: [
      {
        id: 'adjust',
        label: label('Проверить изменение', 'Preview adjustment'),
        code: `
if (!values.wall) throw Error('${label('Укажите стену', 'Pick a wall')}');
const {entity} = await bim.inspect(values.wall);
if (entity.type !== 'Wall') throw Error('${label('Нужна стена', 'Select a wall')}');
return {
  message:entity.name,
  metrics:[{label:'Δ',value:values.delta+' ${label('м', 'm')}'}],
  intent:{type:'pushPullEntity',entityId:entity.id,deltaHeight:values.delta}
};`.trim(),
      },
    ],
  },
  {
    id: 'sample-box',
    title: label('Объём по двум точкам', 'Two-point mass'),
    description: label(
      'Укажите противоположные углы на плоскости XY с отметкой 0.',
      'Pick opposite corners on XY at elevation 0.',
    ),
    fields: [
      { id: 'a', label: label('Первый угол', 'First corner'), type: Kind.Point, plane: 'XY' },
      { id: 'b', label: label('Второй угол', 'Second corner'), type: Kind.Point, plane: 'XY' },
      { id: 'height', label: label('Высота, м', 'Height, m'), type: Kind.Number, min: 0.01, default: 3 },
      { id: 'name', label: label('Название', 'Name'), type: Kind.Text, default: label('Объём', 'Mass') },
    ],
    actions: [
      {
        id: 'build',
        label: label('Показать объём', 'Preview mass'),
        code: `
if (!values.a || !values.b) throw Error('${label('Укажите два угла', 'Pick two corners')}');
const [x,X] = [values.a[0],values.b[0]].sort((a,b)=>a-b);
const [y,Y] = [values.a[1],values.b[1]].sort((a,b)=>a-b);
const outer = [[x,y],[X,y],[X,Y],[x,Y]];
const ring = z => [...outer,outer[0]].map(p=>[...p,z]);
const low=ring(0), high=ring(values.height);
return {
  metrics:[{label:'${label('Объём', 'Volume')}',value:((X-x)*(Y-y)*values.height).toFixed(2)+' ${label('м³', 'm³')}'}],
  lines:[low,high,...outer.map((_,i)=>[low[i],high[i]])],
  intent:{type:'createMass',name:values.name, form:{mode:'extruded',height:values.height,baseOffset:0,base:{kind:'polygon',outer}}}
};`.trim(),
      },
    ],
  },
];
