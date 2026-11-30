import { Marker } from '../helper'

const decorate = () => {}
export class Annotated {
  @decorate
  field!: Marker
}
